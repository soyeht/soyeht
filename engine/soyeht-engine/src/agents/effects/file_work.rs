//! The disk work of an agent's file requests. It runs off the Core lock (ADR 0079) on what was
//! copied under it, and a write is one whole replacement of the file or nothing.

use super::{failure, filesystem, write_failure};
use crate::editor::{
    ResolvedPath,
    agent_review::{AgentWrite, EditorLookup},
};
use serde_json::{Value, json};
use soyeht_acp::{Message, RpcError};
use soyeht_store::agents::NativeRequest;
use std::path::PathBuf;

pub(in crate::agents) const WRITE: &str = "fs/write_text_file";
/// The name of the lookup of a write, for `Hooks::before_disk_work`.
pub(super) const LOOKUP: &str = "agent.file_lookup";

type Answer = std::result::Result<Value, RpcError>;

/// The first disk work of a write: which file its path names. What is done with that file is
/// decided under the lock when it is known.
pub(super) struct Lookup {
    pub(super) root: PathBuf,
    pub(super) path: PathBuf,
    pub(super) content: String,
    pub(super) editor: EditorLookup,
}

/// The file of a write, with its canonical path.
pub(super) struct Found {
    pub(super) root: PathBuf,
    pub(super) path: PathBuf,
    /// The same file as the editor names it, if it is one of the workspace.
    pub(super) in_editor: Option<ResolvedPath>,
    pub(super) content: String,
}

impl Lookup {
    pub(super) fn run(self, request: &NativeRequest) -> std::result::Result<Found, RpcError> {
        let found = filesystem::locate_to_write(&self.root, &self.path)
            .and_then(|path| Ok((self.editor.run(&path)?, path)));
        match found {
            Ok((in_editor, path)) => Ok(Found {
                root: self.root,
                path,
                in_editor,
                content: self.content,
            }),
            Err(error) if write_began(request) => {
                soyeht_platform::log::failure("engine.agent_write_unreconciled", &error);
                Err(interrupted())
            }
            Err(error) => Err(write_failure(&error)),
        }
    }
}

/// The disk work of an agent that is out.
pub(in crate::agents) struct UnderWay {
    /// When it began. The lookup of a write and the write itself are one.
    pub(super) since_ms: i64,
    /// A write whose file is found, and which waits for another job on that file.
    pub(super) waiting: Option<(NativeRequest, Found)>,
}

impl UnderWay {
    pub(in crate::agents) fn since(since_ms: i64) -> Self {
        Self {
            since_ms,
            waiting: None,
        }
    }
}

/// What a file request was decided to do.
pub(super) enum Work {
    Read {
        root: PathBuf,
        path: PathBuf,
        from: usize,
        lines: usize,
    },
    /// A file no editor has open.
    Write {
        root: PathBuf,
        path: PathBuf,
        content: String,
    },
    /// A file the editor has open: it knows the text the write replaces.
    Edit(AgentWrite),
}

/// A request and the work that answers it.
pub(super) struct FileEffect {
    pub(super) request: NativeRequest,
    pub(super) work: Work,
}

/// Whether `request` is a write that began, here or before the engine stopped: it cannot be taken
/// back, so its answer is what became of it.
pub(in crate::agents) fn write_began(request: &NativeRequest) -> bool {
    request.method == WRITE && request.public.get("started").is_some()
}

impl FileEffect {
    /// The write of a file the editor has open.
    pub(super) fn edit(&self) -> Option<&AgentWrite> {
        match &self.work {
            Work::Edit(write) => Some(write),
            Work::Read { .. } | Work::Write { .. } => None,
        }
    }

    pub(super) fn run(&self) -> Answer {
        let recovering = write_began(&self.request);
        match &self.work {
            Work::Read {
                root,
                path,
                from,
                lines,
            } => {
                let text = filesystem::locate(root, path)
                    .and_then(|path| filesystem::read(root, &path))
                    .map_err(|error| failed(&error))?;
                let lines = text.split_inclusive('\n').skip(*from).take(*lines);
                self.within_the_limit(json!({"content":lines.collect::<String>()}))
            }
            Work::Write {
                root,
                path,
                content,
            } if recovering => {
                if filesystem::read(root, path).is_ok_and(|actual| actual == *content) {
                    return Ok(json!({}));
                }
                Err(interrupted())
            }
            Work::Write {
                root,
                path,
                content,
            } => filesystem::require_unmoved(root, path)
                .and_then(|()| {
                    filesystem::write_with_key(root, path, content, &self.request.request_id)
                })
                .map(|()| json!({}))
                .map_err(|error| write_failure(&error)),
            Work::Edit(write) => write
                .run(recovering)
                .map(|()| json!({}))
                .map_err(|error| write_failure(&error)),
        }
    }

    fn within_the_limit(&self, result: Value) -> Answer {
        let message = Message::Response {
            id: self.request.native_id.clone(),
            result: Ok(result.clone()),
        };
        message
            .encode()
            .map(|_| result)
            .map_err(|_| failure("File result exceeds the native message limit"))
    }
}

/// The answer to a write that began before the engine stopped, when nobody can say how it ended.
fn interrupted() -> RpcError {
    failure("Interrupted file write could not be reconciled; inspect the file before retrying")
}

fn failed(error: &crate::errors::Error) -> RpcError {
    failure(error.to_string())
}
