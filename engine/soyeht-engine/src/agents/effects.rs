pub(super) mod file_work;

use super::{
    Changes,
    filesystem::{self, Folder},
};
use crate::{
    core::Core,
    editor::agent_review::{AgentWrite, PreparedAgentWrite},
    errors::{self, Result},
    ports::StorePort,
};
use file_work::{FileEffect, Found, Lookup, UnderWay, Work};
use serde_json::{Value, json};
use soyeht_acp::{Message, RpcError};
use soyeht_protocol::{ErrorKind, error_code};
use soyeht_store::agents::{self, NativeRequest};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use uuid::Uuid;

/// What a file request is to do.
enum Step {
    Read(Work),
    Find(Lookup),
}

/// What a file request is to do, or why it is refused.
type Decided = std::result::Result<Step, RpcError>;

/// The key of the work on the files of one agent that no editor has open.
const FILES_PREFIX: &str = "agent.files:";
/// The key of the lookup of the file that one agent writes.
const LOOKUP_PREFIX: &str = "agent.file_lookup:";
/// How long the disk may take for one piece of work before the agent is told that it does not
/// answer. The work cannot be stopped, and nothing else is written for the agent until it ends.
pub(super) const FILE_WAIT_MS: i64 = 60_000;

/// The disk work of an agent's file requests.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum FileWork {
    Idle,
    Running,
    /// It runs for longer than [`FILE_WAIT_MS`].
    Stuck,
}

pub fn finish(
    request: &NativeRequest,
    result: std::result::Result<Value, RpcError>,
    changes: &mut Changes,
) {
    let native = Message::Response {
        id: request.native_id.clone(),
        result,
    };
    changes
        .answers
        .push((request.request_id.clone(), json!({"native":native.value()})));
    changes.outgoing.push(native);
}

/// The answer to a request the engine refuses because of where it is, not because it failed: the
/// generated code of `invalid_params`, as the path is not one an agent may give. (`-32002`, the
/// code of `unauthorized`, is what an adapter reads as "session not found".)
fn write_refused(message: impl Into<String>) -> RpcError {
    let message = message.into();
    i32::try_from(error_code(&ErrorKind::InvalidParams)).map_or_else(
        |_| failure(message.clone()),
        |code| RpcError {
            code,
            message: message.clone(),
            data: None,
        },
    )
}

/// The answer to a write that failed.
fn write_failure(error: &errors::Error) -> RpcError {
    file_failure("engine.agent_write_refused", error)
}

/// The answer to a read that failed.
fn read_failure(error: &errors::Error) -> RpcError {
    file_failure("engine.agent_read_refused", error)
}

/// The refusal of a path keeps its code, the rest are failures. Each refusal is logged as `refused`,
/// wherever the path was refused.
fn file_failure(refused: &str, error: &errors::Error) -> RpcError {
    if let Some(reason) = filesystem::refusal_reason(error) {
        // The kind only, so that an agent that probes for the folder shows in the log.
        soyeht_platform::log::event(refused, &[("reason", reason)]);
        write_refused(error.to_string())
    } else {
        failure(error.to_string())
    }
}

pub fn failure(message: impl Into<String>) -> RpcError {
    RpcError {
        code: -32603,
        message: message.into(),
        data: None,
    }
}

/// The lines a read asked for, from its first one, counted from 1.
fn decide_read(folder: &Arc<Folder>, path: &Path, params: &Value) -> Decided {
    let positive = |name: &str, otherwise: usize, refusal: &str| {
        params.get(name).map_or(Ok(otherwise), |value| {
            value
                .as_u64()
                .filter(|n| *n > 0)
                .map(|n| usize::try_from(n).unwrap_or(usize::MAX))
                .ok_or_else(|| failure(refusal))
        })
    };
    Ok(Step::Read(Work::Read {
        folder: Arc::clone(folder),
        path: path.to_owned(),
        from: positive("line", 1, "Line must be a positive integer")? - 1,
        lines: positive("limit", usize::MAX, "Line limit must be a positive integer")?,
    }))
}

impl Core {
    /// Starts what the agent of `pane` asked of its files. Each request is decided here, on a copy
    /// of its inputs, and its disk work runs off the lock: where its path leads is a part of that. One
    /// piece of work of an agent runs at a time, so its requests take effect in the order it made
    /// them: reads that follow each other go together, a write goes alone.
    pub fn run_native_files(&mut self, pane: &str) -> Result<()> {
        if self.file_work_of(pane)? != FileWork::Idle {
            return self.start_waiting_write(pane);
        }
        let requests = self
            .store
            .agent_open_requests(pane)
            .map_err(errors::storage)?;
        let mut reads = Vec::new();
        for request in requests
            .into_iter()
            .filter(|r| r.method.starts_with("fs/"))
            .take(4)
        {
            let folder = self.agent_folder(pane)?;
            match self.decide_file_request(pane, &folder, &request)? {
                Err(error) => self.answer_file_request(&request, Err(error), None)?,
                Ok(Step::Read(work)) => reads.push(FileEffect { request, work }),
                Ok(Step::Find(lookup)) if reads.is_empty() => {
                    return self.start_file_lookup(pane, request, lookup);
                }
                Ok(Step::Find(_)) => break,
            }
        }
        if reads.is_empty() {
            return Ok(());
        }
        let (key, since_ms) = (format!("{FILES_PREFIX}{pane}"), self.now_ms());
        self.start_file_work(pane, key, since_ms, reads)
    }

    /// The folder that the files of the agent are held to: one and the same until the pane is given
    /// another, as that of a task is.
    fn agent_folder(&mut self, pane: &str) -> Result<Arc<Folder>> {
        let spelled = PathBuf::from(&self.pane(pane)?.stored.pane.cwd);
        let agent = errors::invariant(self.agents.get_mut(pane), "Agent runtime disappeared")?;
        let kept = agent.folder.take().filter(|kept| kept.spelled == spelled);
        let folder = kept.unwrap_or_else(|| Arc::new(Folder::new(spelled)));
        agent.folder = Some(Arc::clone(&folder));
        Ok(folder)
    }

    fn decide_file_request(
        &self,
        pane: &str,
        folder: &Arc<Folder>,
        request: &NativeRequest,
    ) -> Result<Decided> {
        let saved = &self.pane(pane)?.stored.pane;
        let session = request.params["sessionId"].as_str();
        if request.generation != saved.generation || !self.agent_state(pane)?.owns_session(session)
        {
            return Ok(Err(failure("Native effect belongs to another session")));
        }
        let Some(path) = request.params["path"].as_str() else {
            return Ok(Err(failure("Absolute file path is required")));
        };
        let path = Path::new(path);
        Ok(match request.method.as_str() {
            "fs/read_text_file" => decide_read(folder, path, &request.params),
            file_work::WRITE => self.decide_file_write(pane, folder, path, request),
            _ => Err(RpcError {
                code: -32601,
                message: "Unknown filesystem method".into(),
                data: None,
            }),
        })
    }

    fn decide_file_write(
        &self,
        pane: &str,
        folder: &Arc<Folder>,
        path: &Path,
        request: &NativeRequest,
    ) -> Decided {
        let content = request.params["content"]
            .as_str()
            .ok_or_else(|| failure("Text content is required"))?;
        // By its name, before the disk is asked where it leads, which is judged too.
        let editor = if folder.names_control(path) {
            Err(filesystem::control_refusal())
        } else {
            self.editor_lookup(pane)
        }
        .map_err(|error| write_failure(&error))?;
        Ok(Step::Find(Lookup {
            folder: Arc::clone(folder),
            path: path.to_owned(),
            content: content.to_owned(),
            editor,
        }))
    }

    /// Finds the file of a write and goes on with the write from there.
    fn start_file_lookup(
        &mut self,
        pane: &str,
        request: NativeRequest,
        lookup: Lookup,
    ) -> Result<()> {
        let (hooks, asked) = (Arc::clone(&self.hooks), request.clone());
        let (owner, since_ms) = (pane.to_owned(), self.now_ms());
        let started = self.start_file_job(
            pane,
            format!("{LOOKUP_PREFIX}{pane}"),
            since_ms,
            move || {
                hooks.before_disk_work(file_work::LOOKUP);
                let found = lookup.run(&request);
                (request, found)
            },
            move |core, (request, found)| core.start_found_write(&owner, request, found, since_ms),
        );
        let Err(error) = started else { return Ok(()) };
        self.answer_file_request(&asked, Err(failure(error.to_string())), None)
    }

    /// Goes on with the write that waited for another job on its file.
    fn start_waiting_write(&mut self, pane: &str) -> Result<()> {
        let agent = self.agents.get_mut(pane);
        let under_way = agent.and_then(|agent| {
            let work = &mut agent.files_under_way;
            work.take_if(|work| work.waiting.is_some())
        });
        let Some((since_ms, (request, found))) =
            under_way.and_then(|work| Some((work.since_ms, work.waiting?)))
        else {
            return Ok(());
        };
        self.start_found_write(pane, request, Ok(found), since_ms)
    }

    /// Decides what the write is, by what the editor has at the file that was found, records that it
    /// begins, for an engine that stops before its answer, and starts it.
    fn start_found_write(
        &mut self,
        pane: &str,
        request: NativeRequest,
        found: std::result::Result<Found, RpcError>,
        since_ms: i64,
    ) -> Result<()> {
        if !self.awaits_file_answer(&request)? {
            return Ok(());
        }
        let decided = found.and_then(|found| {
            let edit = found.in_editor.as_ref().map(|relative| {
                self.prepare_agent_write(pane, &found.file, relative, &found.content)
                    .map_err(|error| write_failure(&error))
            });
            Ok((edit.transpose()?.flatten(), found))
        });
        let (edit, found) = match decided {
            Ok(decided) => decided,
            Err(error) => return self.answer_file_request(&request, Err(error), None),
        };
        // The write of a file in the workspace waits while an editor save or check runs on it,
        // whether its tab is open or closed.
        let key = edit
            .as_ref()
            .map_or_else(|| format!("{FILES_PREFIX}{pane}"), AgentWrite::job_key);
        let saving = match found.in_editor.as_deref() {
            Some(relative) => {
                let workspace = &self.pane(pane)?.stored.pane.workspace_id;
                self.disk_job_running_for(workspace, relative)?
            }
            None => false,
        };
        if !self.background.accepts(&key) || saving {
            let waiting = Some((request, found));
            self.mark_files_under_way(pane, Some(UnderWay { since_ms, waiting }));
            return Ok(());
        }
        let work = edit.map_or_else(
            || Work::Write {
                file: found.file,
                content: found.content,
            },
            Work::Edit,
        );
        let effects = vec![FileEffect {
            request: request.clone(),
            work,
        }];
        if file_work::write_began(&request) {
            return self.start_file_work(pane, key, since_ms, effects);
        }
        let started = self
            .start_native_file_effect(&request)
            .and_then(|()| self.start_file_work(pane, key, since_ms, effects));
        // Nothing was written: the next look must not search the disk for a write that never ran.
        let Err(error) = started else { return Ok(()) };
        self.answer_file_request(&request, Err(failure(error.to_string())), None)
    }

    fn start_file_work(
        &mut self,
        pane: &str,
        key: String,
        since_ms: i64,
        effects: Vec<FileEffect>,
    ) -> Result<()> {
        let hooks = Arc::clone(&self.hooks);
        self.start_file_job(
            pane,
            key,
            since_ms,
            move || {
                let run = |effect: FileEffect| {
                    hooks.before_disk_work(&effect.request.method);
                    let result = effect.run();
                    (effect, result)
                };
                effects.into_iter().map(run).collect::<Vec<_>>()
            },
            |core, done| {
                for (effect, result) in done {
                    core.finish_file_effect(&effect, result)?;
                }
                Ok(())
            },
        )
    }

    /// Runs `work` on a thread of its own, as the disk work of the agent since `since_ms`, and
    /// `apply` under the lock when it ends.
    fn start_file_job<T: Send + 'static>(
        &mut self,
        pane: &str,
        key: String,
        since_ms: i64,
        work: impl FnOnce() -> T + Send + 'static,
        apply: impl FnOnce(&mut Core, T) -> Result<()> + Send + 'static,
    ) -> Result<()> {
        if !self.background.accepts(&key) {
            return Ok(());
        }
        self.mark_files_under_way(pane, Some(UnderWay::since(since_ms)));
        self.background.run_alone(&key);
        let owner = pane.to_owned();
        let started = self.spawn_prompt_background(
            key,
            move || Ok(work()),
            move |core, done| {
                core.mark_files_under_way(&owner, None);
                apply(core, done?)
            },
            |_| true,
        );
        if started.is_err() {
            self.mark_files_under_way(pane, None);
        }
        started
    }

    fn mark_files_under_way(&mut self, pane: &str, work: Option<UnderWay>) {
        if let Some(agent) = self.agents.get_mut(pane) {
            agent.files_under_way = work;
        }
    }

    pub(super) fn file_work_of(&mut self, pane: &str) -> Result<FileWork> {
        let Some(since_ms) = self
            .agents
            .require(pane)?
            .files_under_way
            .as_ref()
            .map(|work| work.since_ms)
        else {
            return Ok(FileWork::Idle);
        };
        Ok(
            if self.wait_elapsed(pane, "files", since_ms, FILE_WAIT_MS) {
                FileWork::Stuck
            } else {
                FileWork::Running
            },
        )
    }

    /// Answers a file request that the disk keeps waiting. A write that is out can still end: the
    /// editor records it then, as that of an agent that no longer waits.
    pub(super) fn answer_stuck_file_request(&mut self, request: &NativeRequest) -> Result<()> {
        let message = if file_work::write_began(request) {
            "The disk does not answer. The file may still be written: read it before you write it again"
        } else {
            "The disk does not answer. Nothing was read or written"
        };
        self.answer_file_request(request, Err(failure(message)), None)
    }

    /// Records what a write left on the disk and answers the request. The agent may be gone by now,
    /// or its request decided without it: the editor still learns who wrote its file.
    fn finish_file_effect(
        &mut self,
        effect: &FileEffect,
        result: std::result::Result<Value, RpcError>,
    ) -> Result<()> {
        let mut written = None;
        if result.is_ok()
            && let Some(write) = effect.edit()
        {
            match self.agent_write_change(write) {
                Ok(change) => written = change,
                // The text is on the disk, and the agent is told so. The editor finds it there at
                // its next look at the file.
                Err(error) => {
                    soyeht_platform::log::failure("engine.agent_write_unrecorded", &error)
                }
            }
        }
        if self.awaits_file_answer(&effect.request)? {
            return self.answer_file_request(&effect.request, result, written);
        }
        written.map_or(Ok(()), |write| self.save_agent_write(write))
    }

    fn awaits_file_answer(&self, request: &NativeRequest) -> Result<bool> {
        let live = self.agents.has(&request.pane_id)
            && self.panes.get(&request.pane_id).is_some_and(|pane| {
                !pane.stored.closed && pane.stored.pane.generation == request.generation
            });
        if !live {
            return Ok(false);
        }
        let stored = self
            .store
            .agent_request(&request.request_id)
            .map_err(errors::storage)?;
        Ok(stored.is_some_and(|stored| stored.result.is_none()))
    }

    fn answer_file_request(
        &mut self,
        request: &NativeRequest,
        result: std::result::Result<Value, RpcError>,
        written: Option<PreparedAgentWrite>,
    ) -> Result<()> {
        let state = self.agent_state(&request.pane_id)?;
        let saved = self.pane(&request.pane_id)?.stored.clone();
        let mut changes = Changes::default();
        if let Some(write) = written {
            changes.editor_agent_write = Some(write.change);
            changes.events.extend(write.events);
        }
        finish(request, result, &mut changes);
        self.commit_agent(saved, state, changes, None, json!({}))?;
        Ok(())
    }

    fn start_native_file_effect(&mut self, request: &NativeRequest) -> Result<()> {
        let now_ms = self.now_ms();
        StorePort::mutate(
            &mut self.store,
            "native-effect",
            &Uuid::new_v4().to_string(),
            "start",
            |tx| {
                agents::start_effect(tx, &request.request_id, &json!({"at":now_ms}))?;
                Ok((json!({}), vec![]))
            },
        )
        .map_err(errors::storage)?;
        Ok(())
    }
}

pub fn receive(
    pane: &str,
    generation: u32,
    from: u64,
    id: Value,
    method: String,
    params: Value,
    now_ms: i64,
) -> NativeRequest {
    let expires_ms = if method == "terminal/wait_for_exit" {
        i64::MAX
    } else {
        now_ms + 30_000
    };
    NativeRequest {
        request_id: Uuid::new_v4().to_string(),
        pane_id: pane.into(),
        generation,
        source_seq: from,
        native_id: id,
        method,
        params,
        public: json!({}),
        expires_ms,
        result: None,
    }
}

pub fn require_session(state: &super::state::State, params: &Value) -> Result<()> {
    if !state.owns_session(params["sessionId"].as_str()) {
        return Err(errors::invalid("Native effect belongs to another session"));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
