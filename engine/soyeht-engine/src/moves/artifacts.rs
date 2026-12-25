//! What a move packs (contract 26, sections 8.4 and 9.2): the git artifact (the bundle of the
//! work, when there is one) and the transcript artifact, each kept as a file under
//! `<data>/moves/<moveId>/`, split into parts of `movePartBytes`, hashed whole and part by
//! part, and read back one part at a time by `move.part.get`.

use super::READ_DEADLINE;
use crate::{
    agents::state::State,
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
    immutable_file::hex_digest,
    model,
    offload::Offload,
};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use soyeht_protocol::{
    AttachmentRef, MoveArtifact, MoveArtifactKind, MoveManifest, MovePart, MovePartGetParams,
    MoveState, PromptAttachment, PromptItem, TranscriptMessage, limits,
};
use soyeht_store::{database::Store, moves};
use std::{
    fs::File,
    io::Read as _,
    path::{Path, PathBuf},
};
use uuid::Uuid;

pub(super) const GIT_FILE: &str = "git.bundle";
pub(super) const TRANSCRIPT_FILE: &str = "transcript.json";
pub(super) const NATIVE_FILE: &str = "native.bin";
const MOVES_DIRECTORY: &str = "moves";
/// The version of the transcript artifact's document.
pub(super) const TRANSCRIPT_VERSION: u32 = 1;
/// Room kept in the transcript artifact for the document around the messages and the queue.
const TRANSCRIPT_SLACK: usize = 4000;

/// The folder a move keeps its artifacts in.
pub(super) fn directory(data: &Path, move_id: &str) -> PathBuf {
    data.join(MOVES_DIRECTORY).join(move_id)
}

fn file_name(kind: &MoveArtifactKind) -> Option<&'static str> {
    match kind {
        MoveArtifactKind::Git => Some(GIT_FILE),
        MoveArtifactKind::Transcript => Some(TRANSCRIPT_FILE),
        MoveArtifactKind::Native => Some(NATIVE_FILE),
    }
}

/// The folder for the artifacts of a move, made owner-only when it is not there yet and left as
/// it is when it is: the target's parts arrive one request at a time.
pub(super) fn ensure_directory(data: &Path, move_id: &str) -> Result<PathBuf> {
    let parent = data.join(MOVES_DIRECTORY);
    ensure_private(&parent)?;
    let folder = directory(data, move_id);
    ensure_private(&folder)?;
    Ok(folder)
}

fn ensure_private(folder: &Path) -> Result<()> {
    match soyeht_platform::fs::create_private_dir(folder) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(errors::io(error)),
    }
}

/// An empty folder for the artifacts of a move, owner-only, made again when a stop of the engine
/// left an earlier try behind.
pub(super) fn fresh_directory(data: &Path, move_id: &str) -> Result<PathBuf> {
    remove(&directory(data, move_id));
    ensure_directory(data, move_id)
}

/// Takes the artifacts of a move away. A folder that is already gone is what was asked for.
pub(super) fn remove(folder: &Path) {
    match std::fs::remove_dir_all(folder) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            soyeht_platform::log::failure("engine.move_artifacts_remove_failed", &errors::io(error))
        }
    }
}

/// Takes away the folder of every move that is not in `open`: a stop of the engine between the
/// end of a move and the removal of its folder (or a part written after the end) leaves one. A
/// folder touched after `before` belongs to a move begun since `open` was read, and stays.
pub(super) fn sweep(
    data: &Path,
    open: &std::collections::BTreeSet<String>,
    before: std::time::SystemTime,
) {
    let Ok(listing) = std::fs::read_dir(data.join(MOVES_DIRECTORY)) else {
        // ignored: no folder of moves means nothing to sweep
        return;
    };
    for entry in listing.flatten() {
        let held = entry
            .file_name()
            .to_str()
            .is_some_and(|id| open.contains(id));
        let newer = entry
            .metadata()
            .and_then(|found| found.modified())
            .map_or(true, |modified| modified >= before);
        if !held && !newer {
            remove(&entry.path());
        }
    }
}

/// The artifact `kind` that the file holds: its size, its hash and the hash of each part.
pub(super) fn describe(folder: &Path, kind: MoveArtifactKind) -> Result<MoveArtifact> {
    let name = file_name(&kind).ok_or_else(|| errors::internal("Unknown move artifact"))?;
    let mut file = File::open(folder.join(name)).map_err(errors::io)?;
    let mut whole = Sha256::new();
    let mut part_hashes = Vec::new();
    let mut bytes = 0u64;
    loop {
        let mut part = Vec::new();
        (&mut file)
            .take(limits::MOVE_PART_BYTES as u64)
            .read_to_end(&mut part)
            .map_err(errors::io)?;
        if part.is_empty() {
            break;
        }
        bytes += part.len() as u64;
        whole.update(&part);
        part_hashes.push(hex_digest(&part));
    }
    Ok(MoveArtifact {
        kind,
        bytes: bytes.to_string(),
        sha256: format!("{:x}", whole.finalize()),
        parts: u32::try_from(part_hashes.len()).map_err(|_| errors::internal("Too many parts"))?,
        part_hashes,
    })
}

#[derive(Serialize)]
struct TranscriptArtifact<'a> {
    version: u32,
    /// In the order of the pane's own message sequence, oldest first.
    messages: &'a [TranscriptMessage],
    /// The prompts that were waiting. The target keeps them paused (section 6.4).
    queue: &'a [PromptItem],
}

/// An attachment travels as its description only (contract 26, section 9.2): its name, type, size
/// and thumbnail. The bytes stay on the source, and the path that names them on this machine, a
/// path in the person's own folders, is not the target's to read.
fn description_only(attachments: &mut Option<Vec<PromptAttachment>>) {
    for attachment in attachments.iter_mut().flatten() {
        attachment.attachment_id = None;
        attachment.data = None;
        attachment.path = None;
    }
}

fn encoded_len(value: &impl Serialize) -> Result<usize> {
    errors::json_bytes(value).map(|bytes| bytes.len() + 1)
}

/// The transcript artifact of a pane: its messages, the newest that fit within
/// `moveTranscriptBytes` (the oldest are left out first), and its queue. The draft is a marker
/// that somebody is typing, with no text, so there is nothing of it to carry.
///
/// A prompt that goes as waiting may have its row already (`agents::early_rows`). The row stays
/// here: the target gives rows and prompts ids of its own, so it could not tell that they are one
/// message, would give the row to the new session as delivered and write another when it runs.
pub(super) fn transcript(store: &Store, pane: &str, state: &State) -> Result<Vec<u8>> {
    let budget = limits::MOVE_TRANSCRIPT_BYTES.saturating_sub(TRANSCRIPT_SLACK);
    transcript_within(budget, store, pane, state)
}

fn transcript_within(
    mut budget: usize,
    store: &Store,
    pane: &str,
    state: &State,
) -> Result<Vec<u8>> {
    let mut kept_queue = Vec::new();
    for item in &state.queue {
        let mut item = item.clone();
        description_only(&mut item.attachments);
        let size = encoded_len(&item)?;
        if size > budget {
            break;
        }
        budget -= size;
        kept_queue.push(item);
    }
    // Only of what goes: a prompt with no room in the artifact is not lost while its row is there.
    let waiting = state.early_rows.of(&kept_queue);
    let mut newest_first: Vec<TranscriptMessage> = Vec::new();
    let mut before = None;
    'pages: loop {
        let page =
            soyeht_store::agents::transcript(store, pane, before, limits::TRANSCRIPT_PAGE_MESSAGES)
                .map_err(errors::storage)?;
        for mut message in page.items.into_iter().rev() {
            if waiting.contains(message.local_id.as_str()) {
                continue;
            }
            description_only(&mut message.attachments);
            let size = encoded_len(&message)?;
            if size > budget {
                break 'pages;
            }
            budget -= size;
            newest_first.push(message);
        }
        match page.next_cursor {
            Some(cursor) => {
                before = Some(
                    cursor
                        .parse::<u64>()
                        .map_err(|_| errors::internal("Transcript cursor is invalid"))?,
                );
            }
            None => break,
        }
    }
    newest_first.reverse();
    errors::json_bytes(&TranscriptArtifact {
        version: TRANSCRIPT_VERSION,
        messages: &newest_first,
        queue: &kept_queue,
    })
}

/// How many bytes of the whole move the parts before `index` of `kind` and the artifacts before
/// it hold, with the total: what `move.progress` says while the carrier reads.
fn sent(manifest: &MoveManifest, kind: &MoveArtifactKind, index: u32) -> (u32, u32) {
    let mut done = 0u64;
    let mut total = 0u64;
    let mut reached = false;
    for artifact in &manifest.artifacts {
        let bytes = artifact.bytes.parse::<u64>().unwrap_or(0);
        total += bytes;
        if artifact.kind == *kind {
            let through = (u64::from(index) + 1) * limits::MOVE_PART_BYTES as u64;
            done += through.min(bytes);
            reached = true;
        } else if !reached {
            done += bytes;
        }
    }
    let clamp = |value: u64| u32::try_from(value).unwrap_or(u32::MAX);
    (clamp(done), clamp(total))
}

/// `move.part.get`: one part of an artifact, as the attachment of the response. The file is read
/// and checked against the manifest off the Core lock.
pub(super) fn part_get(core: &mut Core, params: &Value) -> Result<Outcome> {
    let request: MovePartGetParams = model::typed_params(params)?;
    let row = moves::get(&core.store, &request.move_id)
        .map_err(errors::storage)?
        .filter(|row| matches!(row.state, MoveState::Prepared | MoveState::Committing))
        .ok_or_else(|| errors::not_found("Move not found"))?;
    let manifest = errors::required(row.manifest.clone(), "The move has no manifest yet")?;
    let artifact = manifest
        .artifacts
        .iter()
        .find(|artifact| artifact.kind == request.artifact)
        .ok_or_else(|| errors::not_found("The move has no such artifact"))?;
    let name = file_name(&artifact.kind)
        .ok_or_else(|| errors::not_found("The move has no such artifact"))?;
    let expected = artifact
        .part_hashes
        .get(request.index as usize)
        .cloned()
        .ok_or_else(|| errors::invalid("The artifact has no such part"))?;
    let folder = directory(&core.directory, &row.move_id);
    let index = request.index;
    let id = row.move_id.clone();
    let (done, total) = sent(&manifest, &artifact.kind, index);
    let last = index + 1 == artifact.parts;
    let kind = artifact.kind.clone();
    crate::keep_awake::note_work(core);
    super::status::progress(
        core,
        &id,
        soyeht_protocol::MovePhase::Sending,
        done,
        total,
        last,
    );
    Ok(Outcome::Offload(
        Offload::new(
            "Reading a part of the move timed out",
            READ_DEADLINE,
            move || {
                let offset = u64::from(index) * limits::MOVE_PART_BYTES as u64;
                let (_, bytes) = soyeht_platform::fs::read_regular_range_under(
                    &folder,
                    Path::new(name),
                    offset,
                    limits::MOVE_PART_BYTES as u64,
                    limits::MOVE_BYTES as u64,
                )
                .map_err(errors::io)?;
                if hex_digest(&bytes) != expected {
                    return Err(errors::internal("A part of the move changed on disk"));
                }
                Ok(bytes)
            },
            move |_, bytes| {
                let bytes = bytes?;
                let reference = AttachmentRef {
                    attachment_id: Uuid::new_v4().to_string(),
                    mime_type: "application/octet-stream".into(),
                    name: format!("{id}-{}-{index}", errors::wire_name(&kind)),
                    bytes: bytes.len().to_string(),
                };
                let result = model::to_value(&MovePart {
                    index,
                    bytes: bytes.len().to_string(),
                    sha256: hex_digest(&bytes),
                    data: reference.clone(),
                })?;
                Ok(Outcome::Attachment {
                    result,
                    reference,
                    bytes,
                })
            },
        )
        .concurrent(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::{Changes, early_rows};
    use soyeht_protocol::{PromptAttachmentKind, PromptOrigin};

    #[test]
    fn an_attachment_travels_as_its_description_without_its_path_or_bytes() {
        let mut attachments = Some(vec![PromptAttachment {
            kind: PromptAttachmentKind::Image,
            name: "shot.png".into(),
            mime_type: "image/png".into(),
            bytes: "12".into(),
            attachment_id: Some("0f8fad5b-d9cb-469f-a165-70867728950e".into()),
            data: Some("AAAA".into()),
            path: Some("/Users/someone/Library/shot.png".into()),
            thumbnail: Some("thumb".into()),
        }]);
        description_only(&mut attachments);
        let kept = &attachments.unwrap()[0];
        assert_eq!(
            (kept.name.as_str(), kept.bytes.as_str()),
            ("shot.png", "12")
        );
        assert_eq!(kept.thumbnail.as_deref(), Some("thumb"));
        assert!(kept.attachment_id.is_none() && kept.data.is_none() && kept.path.is_none());
    }

    #[test]
    fn a_prompt_goes_as_waiting_or_as_its_row_when_the_queue_has_no_room() {
        let (mut core, root) = crate::test_panes::core_with_workspace("w");
        crate::test_panes::insert_agent_pane(&mut core, &root, "agent", "w");
        let saved = core.pane("agent").unwrap().stored.clone();
        let mut state = core.agent_state("agent").unwrap();
        let mut changes = Changes::default();
        let long = "long".repeat(500);
        for text in [long.as_str(), "short"] {
            let prompt = state
                .enqueue(text.into(), PromptOrigin::Human, "now".into())
                .unwrap();
            early_rows::write(&mut state, 1, &prompt, &mut changes).unwrap();
        }
        core.commit_agent(saved, state.clone(), changes, None, serde_json::json!({}))
            .unwrap();
        let sent = |budget| {
            let bytes = transcript_within(budget, &core.store, "agent", &state).unwrap();
            let document: Value = serde_json::from_slice(&bytes).unwrap();
            ["messages", "queue"].map(|part| {
                let items = document[part].as_array().unwrap().iter();
                items
                    .map(|item| item["text"].as_str().unwrap().to_owned())
                    .collect::<Vec<_>>()
            })
        };
        let short = "short".to_owned();
        assert_eq!(sent(1_000_000), [vec![], vec![long.clone(), short.clone()]]);
        // The first prompt has no room, so none waits there: the newest rows go as before.
        assert_eq!(sent(1_000), [vec![short], vec![]]);
        crate::test_paths::remove_after(core, &root);
    }
}
