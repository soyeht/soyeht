//! `file.read` and the first page of `file.open`: lines of a text with its colors.
//!
//! Nothing here parses under the Core lock (ADR 0079). A page of the text the editor holds is
//! answered at once when its colors are there. When they are on their way the request waits for
//! them off the lock, for a short time, and then answers with the colors there are. A page of any
//! other text (a version, the disk, a draft in a conflict) is made in the request's own job.

use super::{
    persistence::parameters,
    service::text_of,
    syntax_trees::{KEY_BUDGET, READ_WAIT, page_of, tree_on_its_way},
};
use crate::{core::Core, dispatch::Outcome, errors, errors::Result, offload::Offload};
use serde_json::Value;
use soyeht_protocol::{
    EditorContentSource, EditorLine, FileReadParams, FileReadResult,
    method::{FILE_OPEN, FILE_READ},
    shared_text::SharedText,
};
use soyeht_store::editor::{EditorFile, document_of_lines};
use std::time::{Duration, Instant};

/// How much longer than its work such a request may take before it is answered as failed. More than
/// the `WAIT_SLACK` of the other waits: it holds no lock, and on a busy machine a late page is worth
/// more than a refusal.
const SLACK: Duration = Duration::from_secs(10);
const LATE: &str = "The page of the file took too long";

/// Whether the reply to `method` has a page of a text, whose colors it may wait for.
pub(crate) fn shows_a_page(method: &str) -> bool {
    matches!(method, FILE_OPEN | FILE_READ)
}

pub(crate) fn file_page(
    core: &mut Core,
    connection: &str,
    method: &str,
    params: &Value,
) -> Result<Outcome> {
    if method == FILE_OPEN {
        file_open_with_colors(core, connection, params)
    } else {
        file_read(core, params)
    }
}

fn file_read(core: &mut Core, params: &Value) -> Result<Outcome> {
    let request: FileReadParams = parameters(params, "read")?;
    read_page(core, request, Instant::now() + READ_WAIT)
}

/// The page of `request`. One of the text the editor holds waits for its colors until `until`.
fn read_page(core: &mut Core, request: FileReadParams, until: Instant) -> Result<Outcome> {
    let file = core.editor.stored(&request.file_id)?;
    if request
        .revision
        .as_deref()
        .is_some_and(|revision| revision.parse::<u64>().ok() != Some(file.revision))
    {
        return Err(errors::stale_version("File revision changed"));
    }
    let (source, text) = read_source(core, file, &request)?;
    let (from, count) = (request.from_line as usize, request.line_count as usize);
    if core.editor.holds(&request.file_id, &text) {
        let file_id = request.file_id.clone();
        return after_colors(core, &file_id, until, true, move |core, waited| {
            if waited {
                // The person may have typed meanwhile: the page is of the text there is now.
                return read_page(core, request, until);
            }
            let lines = core.editor.page(&request.file_id, from, count)?;
            read_result(core, &request, source, lines)
        });
    }
    let language = file.language.clone();
    let disk_revision = file.disk_revision;
    Ok(Outcome::Offload(
        Offload::new(
            LATE,
            KEY_BUDGET + SLACK,
            move || page_of(text, language, from, count),
            move |core, lines| {
                let lines = lines?;
                // Another program wrote the file meanwhile. The answer names the text there is now,
                // and a choice of a conflict must be about what the person saw: read it again.
                if source == EditorContentSource::Disk
                    && core.editor.stored(&request.file_id)?.disk_revision != disk_revision
                {
                    if Instant::now() >= until + SLACK {
                        return Err(errors::stale_version("The file keeps changing on the disk"));
                    }
                    return read_page(core, request, until);
                }
                read_result(core, &request, source, lines)
            },
        )
        .concurrent(),
    ))
}

/// Runs `answer` when the tree of the file's text is there or is not worth waiting for: at once,
/// with `false`, or with `true` after a wait off the lock.
fn after_colors(
    core: &mut Core,
    file_id: &str,
    until: Instant,
    concurrent: bool,
    answer: impl FnOnce(&mut Core, bool) -> Result<Outcome> + Send + 'static,
) -> Result<Outcome> {
    let left = until.saturating_duration_since(Instant::now());
    let coming = tree_on_its_way(core, file_id);
    let Some(done) = coming.filter(|_| !left.is_zero()) else {
        return answer(core, false);
    };
    let offload = Offload::new(
        LATE,
        left + SLACK,
        move || Ok(done.wait(left)),
        move |core, ended| {
            // Whether it ended or not, the page is of what there is now.
            ended?;
            core.apply_background();
            answer(core, true)
        },
    );
    Ok(Outcome::Offload(if concurrent {
        offload.concurrent()
    } else {
        offload
    }))
}

fn read_result(
    core: &Core,
    request: &FileReadParams,
    source: EditorContentSource,
    lines: Vec<EditorLine>,
) -> Result<Outcome> {
    let result = FileReadResult {
        file: core.editor.wire_document(&request.file_id)?,
        save_failure: core.editor.save_failure(&request.file_id),
        source,
        from_line: request.from_line,
        to_line: request.from_line.saturating_add(lines.len() as u32),
        lines,
    };
    serde_json::to_value(result)
        .map(Outcome::Reply)
        .map_err(|_| errors::internal("File read result serialization failed"))
}

fn read_source(
    core: &Core,
    file: &EditorFile,
    request: &FileReadParams,
) -> Result<(EditorContentSource, SharedText)> {
    let source = request
        .source
        .clone()
        .unwrap_or(EditorContentSource::Buffer);
    if source != EditorContentSource::History && request.version_id.is_some() {
        return Err(errors::invalid("versionId is only valid for history reads"));
    }
    let text = match source {
        EditorContentSource::Buffer => text_of(file).clone(),
        EditorContentSource::Disk => file
            .conflict_text
            .clone()
            .unwrap_or_else(|| file.disk_text.clone()),
        EditorContentSource::Draft => file
            .draft_text
            .clone()
            .ok_or_else(|| errors::not_found("File has no draft"))?,
        EditorContentSource::History => {
            let version = request
                .version_id
                .as_deref()
                .ok_or_else(|| errors::invalid("History reads require versionId"))?;
            core.store
                .file_version(&file.file_id, version)
                .map_err(errors::storage)?
                .ok_or_else(|| errors::not_found("File version not found"))?
                .content
        }
    };
    Ok((source, text))
}

/// `file.open`, whose first page has its colors when they are ready soon.
fn file_open_with_colors(core: &mut Core, connection: &str, params: &Value) -> Result<Outcome> {
    let reply = core.file_open(connection, params)?;
    color_first_page(core, reply, Instant::now() + READ_WAIT)
}

fn color_first_page(core: &mut Core, mut reply: Value, until: Instant) -> Result<Outcome> {
    let file_id = reply["file"]["fileId"].as_str().unwrap_or_default();
    let file_id = file_id.to_owned();
    // In its place among the requests of the connection: the client shows this file next.
    after_colors(core, &file_id, until, false, move |core, waited| {
        if waited {
            return color_first_page(core, reply, until);
        }
        let Some(page) = colored_page(core, &reply) else {
            return Ok(Outcome::Reply(reply));
        };
        reply["viewport"]["lines"] = serde_json::to_value(page)
            .map_err(|_| errors::internal("File open result serialization failed"))?;
        Ok(Outcome::Reply(reply))
    })
}

/// The lines of the page in `reply` with their colors, when the file still has the text the
/// reply is of and there are any.
fn colored_page(core: &Core, reply: &Value) -> Option<Vec<EditorLine>> {
    let file_id = reply["file"]["fileId"].as_str()?;
    let revision = core.editor.colored_revision(file_id)?;
    let viewport = &reply["viewport"];
    if viewport["file"]["revision"].as_str() != Some(revision.to_string().as_str()) {
        return None;
    }
    let line = |name: &str| {
        viewport[name]
            .as_u64()
            .and_then(|line| line.try_into().ok())
    };
    let (from, to): (usize, usize) = (line("fromLine")?, line("toLine")?);
    let page = core
        .editor
        .page(file_id, from, to.checked_sub(from)?)
        .ok()?; // ignored: the reply has this page without colors
    // Colors can make a page too long for one message: the lines count more than they do.
    (page.len() == to - from).then_some(page)
}

impl super::Service {
    /// What the clients are told about the open file.
    pub(super) fn wire_document(&self, file_id: &str) -> Result<soyeht_protocol::FileDocument> {
        let file = self.stored(file_id)?;
        let held = self.open.get(file_id).and_then(|item| item.document());
        match held {
            Some(document) => document_of_lines(file, document.buffer().line_count()),
            None => soyeht_store::editor::document(file),
        }
        .map_err(errors::storage)
    }

    /// The revision of the file's text, when the text has colors.
    fn colored_revision(&self, file_id: &str) -> Option<u64> {
        let item = self.open.get(file_id)?;
        item.document()?.has_tree().then_some(item.file.revision)
    }
}
