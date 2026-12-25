//! The disk work of an agent's file requests. It runs off the Core lock (ADR 0079) on what was
//! copied under it, and a write is one whole replacement of the file or nothing.

use super::{failure, filesystem, write_failure};
use crate::editor::agent_review::AgentWrite;
use serde_json::{Value, json};
use soyeht_acp::{Message, RpcError};
use soyeht_store::agents::NativeRequest;
use std::path::PathBuf;

pub(in crate::agents) const WRITE: &str = "fs/write_text_file";

type Answer = std::result::Result<Value, RpcError>;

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
    pub(super) fn is_read(&self) -> bool {
        matches!(self.work, Work::Read { .. })
    }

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
                let text = filesystem::read(root, path).map_err(|error| failed(&error))?;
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
                Err(failure(
                    "Interrupted file write could not be reconciled; inspect the file before retrying",
                ))
            }
            Work::Write {
                root,
                path,
                content,
            } => filesystem::write_with_key(root, path, content, &self.request.request_id)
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

fn failed(error: &crate::errors::Error) -> RpcError {
    failure(error.to_string())
}
