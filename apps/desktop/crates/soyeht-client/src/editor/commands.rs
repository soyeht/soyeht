//! What the editor asks of the engine, the typed requests that carry it out, and what the
//! engine's answers tell the replica.

use super::refusal::{self, Refusal};
use crate::{Error, Result, commands::key, event::Event, rpc::Rpc};
use serde_json::Value;
use soyeht_protocol::{
    EditorContentSource, EditorTabsListParams, EditorTabsListResult, ErrorKind, FileAuthor,
    FileConflictChoice, FileDocument, FileFindDirection, FileFindParams, FileFindQuery,
    FileFindResult, FileOpenParams, FileOpenResult, FileReadParams, FileReadResult, FileSaveParams,
    FileSaveResult, FileUndoParams, FileUndoResult, FileWriteParams, FileWriteResult,
    ProjectTreeListParams, ProjectTreeListResult, ProjectTreeWatchParams, Request, TextEdit,
    TextPosition,
    client_policy::{EDITOR_SAVE_ATTEMPTS, EDITOR_SAVE_RETRY_MS},
};
use std::time::Duration;

/// The text the engine is asked for, one page at a time.
#[derive(Debug, Clone, PartialEq)]
pub struct PageRequest {
    pub file_id: String,
    pub from_line: u32,
    pub lines: u32,
    /// Which ask for the file's first page this is, numbered by the replica (`load::Attempts`);
    /// 0 for any other read. An answer to a superseded ask is ignored.
    pub attempt: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum EditorCommand {
    /// Open a file in a tab: a preview tab, or a permanent one.
    Open {
        workspace_id: String,
        path: String,
        preview: bool,
        /// Where the file opens, when the person asked for a place in it.
        at: Option<TextPosition>,
    },
    /// Read the lines of a page.
    Read(PageRequest),
    /// Read the lines of a page of the disk text of a conflict (`file/compare.rs`).
    ReadDisk(PageRequest),
    /// Make edits to the revision `base`: the engine refuses them when the file moved on.
    Write {
        file_id: String,
        base: String,
        edits: Vec<TextEdit>,
    },
    /// Undo (or redo) the newest edit the engine recorded, then read the page again.
    Replay {
        file_id: String,
        base: String,
        redo: bool,
    },
    /// Read the page until the engine has saved the file.
    Save(PageRequest),
    /// The person's choice between the two texts of a conflict, made on the version
    /// `disk_revision` of the disk and the draft of `base_revision` that were on screen.
    Keep {
        file_id: String,
        keep: FileConflictChoice,
        disk_revision: String,
        base_revision: String,
    },
    Tabs {
        workspace_id: String,
        /// Which ask for the workspace's tabs this is, numbered by the replica
        /// (`load::Attempts`).
        attempt: u64,
    },
    List {
        workspace_id: String,
        path: String,
        show_ignored: bool,
    },
    Watch {
        workspace_id: String,
        paths: Vec<String>,
    },
    Find {
        /// Numbers the search, so that an answer to an older one is ignored.
        seq: u64,
        file_id: String,
        revision: String,
        query: FileFindQuery,
        from: TextPosition,
        forward: bool,
        page: PageRequest,
    },
}

impl EditorCommand {
    /// Fetches that nothing waits on: they run apart from the writes that carry the typing.
    pub fn is_background(&self) -> bool {
        matches!(
            self,
            Self::Read(_)
                | Self::ReadDisk(_)
                | Self::Save(_)
                | Self::Tabs { .. }
                | Self::List { .. }
                | Self::Watch { .. }
                | Self::Find { .. }
        )
    }
}

/// What went wrong with a request, for the replica to recover.
#[derive(Debug, Clone, PartialEq)]
pub enum Failure {
    /// A write or a replay: the edits the replica made are not the engine's, so it reads the
    /// page again.
    Edit(String),
    /// A read or a save, of the page that starts at `from_line`: nothing waits for it any more.
    /// `reason` is what the pane shows when it holds no page.
    Read {
        file_id: String,
        from_line: u32,
        /// The `attempt` of the request that failed.
        attempt: u64,
        reason: String,
    },
    /// The tabs of a workspace could not be listed: a pane that waits for its file has none.
    Tabs {
        workspace_id: String,
        /// The `attempt` of the request that failed.
        attempt: u64,
        reason: String,
    },
    /// A folder that could not be listed.
    List { workspace_id: String, path: String },
    /// An open that failed for a reason other than a refusal as text: it is the problem banner's,
    /// and an earlier refusal of the workspace no longer describes what the person tried.
    OpenFailed(String),
    /// A read of the disk text; `reason` is `None` when it starts past the end of the text.
    Disk {
        request: PageRequest,
        reason: Option<String>,
    },
    /// A choice of a conflict that was not made: `stale` when the disk changed again first.
    Choice { file_id: String, stale: bool },
    /// A file the engine refused to open as text: its pane says why (`refusal`).
    Refused {
        workspace_id: String,
        refusal: Refusal,
    },
}

/// What the engine told the editor, in the order it happened.
#[derive(Debug, Clone)]
pub enum EditorEvent {
    Opened(Box<FileOpenResult>),
    Page(Box<FileReadResult>),
    /// A page of the disk text of a conflict, asked for as `request`.
    Disk {
        request: PageRequest,
        result: Box<FileReadResult>,
    },
    Written {
        file_id: String,
        result: Box<FileWriteResult>,
    },
    Replayed {
        file_id: String,
        result: Box<FileUndoResult>,
    },
    /// The engine took a choice of a conflict: `file` is what it made of the file.
    Kept {
        file_id: String,
        keep: FileConflictChoice,
        file: Box<FileDocument>,
    },
    Tabs(EditorTabsListResult),
    Listed(Box<ProjectTreeListResult>),
    Found {
        seq: u64,
        file_id: String,
        result: FileFindResult,
    },
    Failed(Failure),
}

fn read(page: &PageRequest) -> FileReadParams {
    FileReadParams {
        file_id: page.file_id.clone(),
        revision: None,
        source: None,
        version_id: None,
        from_line: page.from_line,
        line_count: page.lines,
    }
}

/// The single request an editor command needs, written by `author`; `Save` takes several, and
/// `None` says so.
fn request(command: &EditorCommand, author: &FileAuthor) -> Option<Request> {
    Some(match command {
        EditorCommand::Open {
            workspace_id,
            path,
            preview,
            at,
        } => Request::FileOpen(FileOpenParams {
            workspace_id: workspace_id.clone(),
            path: path.clone(),
            line: at.as_ref().map(|at| at.line),
            // The engine refuses a column past the end of its line, which this client cannot
            // know yet; the caret is placed with the column once the file is open.
            column: None,
            preview: preview.then_some(true),
            idempotency_key: key(),
        }),
        EditorCommand::Read(page) => Request::FileRead(read(page)),
        EditorCommand::ReadDisk(page) => Request::FileRead(FileReadParams {
            source: Some(EditorContentSource::Disk),
            ..read(page)
        }),
        EditorCommand::Write {
            file_id,
            base,
            edits,
        } => Request::FileWrite(FileWriteParams {
            file_id: file_id.clone(),
            base_revision: base.clone(),
            edits: edits.clone(),
            author: author.clone(),
            idempotency_key: key(),
        }),
        EditorCommand::Replay {
            file_id,
            base,
            redo,
        } => {
            let params = FileUndoParams {
                file_id: file_id.clone(),
                base_revision: base.clone(),
                idempotency_key: key(),
            };
            if *redo {
                Request::FileRedo(params)
            } else {
                Request::FileUndo(params)
            }
        }
        EditorCommand::Save(_) => return None,
        EditorCommand::Keep {
            file_id,
            keep,
            disk_revision,
            base_revision,
        } => Request::FileSave(FileSaveParams {
            file_id: file_id.clone(),
            keep: Some(keep.clone()),
            base_revision: Some(base_revision.clone()),
            disk_revision: Some(disk_revision.clone()),
        }),
        EditorCommand::Tabs { workspace_id, .. } => Request::EditorTabsList(EditorTabsListParams {
            workspace_id: workspace_id.clone(),
        }),
        EditorCommand::List {
            workspace_id,
            path,
            show_ignored,
        } => Request::ProjectTreeList(ProjectTreeListParams {
            workspace_id: workspace_id.clone(),
            path: path.clone(),
            show_ignored: show_ignored.then_some(true),
        }),
        EditorCommand::Watch {
            workspace_id,
            paths,
        } => Request::ProjectTreeWatch(ProjectTreeWatchParams {
            workspace_id: workspace_id.clone(),
            paths: paths.clone(),
        }),
        EditorCommand::Find {
            file_id,
            revision,
            query,
            from,
            forward,
            page,
            ..
        } => Request::FileFind(FileFindParams {
            file_id: file_id.clone(),
            revision: revision.clone(),
            query: query.clone(),
            from: from.clone(),
            direction: if *forward {
                FileFindDirection::Next
            } else {
                FileFindDirection::Previous
            },
            visible_from_line: Some(page.from_line),
            visible_line_count: Some(page.lines),
        }),
    })
}

/// Carries `command` out and says what the engine's answer tells the editor.
pub(crate) fn run(rpc: &Rpc, command: &EditorCommand) -> Result<Option<Event>> {
    if let EditorCommand::Save(page) = command {
        return save(rpc, page).map(Some);
    }
    match request(command, &rpc.author()?) {
        Some(request) => outcome(command, rpc.call(&request)?),
        None => Ok(None),
    }
}

/// What the engine's answer to `command` tells the editor.
fn outcome(command: &EditorCommand, result: Value) -> Result<Option<Event>> {
    let event = match command {
        EditorCommand::Open { .. } => {
            EditorEvent::Opened(Box::new(serde_json::from_value(result)?))
        }
        EditorCommand::Read(_) | EditorCommand::Save(_) => {
            EditorEvent::Page(Box::new(serde_json::from_value(result)?))
        }
        EditorCommand::ReadDisk(request) => EditorEvent::Disk {
            request: request.clone(),
            result: Box::new(serde_json::from_value(result)?),
        },
        EditorCommand::Write { file_id, .. } => EditorEvent::Written {
            file_id: file_id.clone(),
            result: Box::new(serde_json::from_value(result)?),
        },
        EditorCommand::Replay { file_id, .. } => EditorEvent::Replayed {
            file_id: file_id.clone(),
            result: Box::new(serde_json::from_value(result)?),
        },
        EditorCommand::Keep { file_id, keep, .. } => EditorEvent::Kept {
            file_id: file_id.clone(),
            keep: keep.clone(),
            file: Box::new(serde_json::from_value::<FileSaveResult>(result)?.file),
        },
        EditorCommand::Tabs { .. } => EditorEvent::Tabs(serde_json::from_value(result)?),
        EditorCommand::List { .. } => {
            EditorEvent::Listed(Box::new(serde_json::from_value(result)?))
        }
        EditorCommand::Watch { .. } => return Ok(None),
        EditorCommand::Find { seq, file_id, .. } => EditorEvent::Found {
            seq: *seq,
            file_id: file_id.clone(),
            result: serde_json::from_value(result)?,
        },
    };
    Ok(Some(Event::Editor(event)))
}

/// What the replica learns when `command` fails in a way its pane says itself, so that the
/// problem banner stays closed: an open the engine refused because the file is not text, a
/// choice of a conflict made after the disk changed again, and a read past the end of the disk
/// text.
pub(crate) fn refused(command: &EditorCommand, error: &Error) -> Option<Event> {
    let failure = match command {
        EditorCommand::Open {
            workspace_id, path, ..
        } => Failure::Refused {
            workspace_id: workspace_id.clone(),
            refusal: Refusal {
                path: path.clone(),
                text: refusal::of_error(error)?,
            },
        },
        EditorCommand::Keep { file_id, .. } if matches!(error, Error::Remote(refusal) if refusal.data.kind == ErrorKind::StaleVersion) => {
            Failure::Choice {
                file_id: file_id.clone(),
                stale: true,
            }
        }
        EditorCommand::ReadDisk(request)
            if request.from_line > 0
                && matches!(error, Error::Remote(refusal) if refusal.data.kind == ErrorKind::InvalidParams) =>
        {
            Failure::Disk {
                request: request.clone(),
                reason: None,
            }
        }
        _ => return None,
    };
    Some(Event::Editor(EditorEvent::Failed(failure)))
}

/// What the replica learns when `command` fails for `reason`, so that it does not wait for an
/// answer.
pub(crate) fn failure(command: &EditorCommand, reason: &str) -> Option<Event> {
    let failure = match command {
        EditorCommand::Write { file_id, .. } | EditorCommand::Replay { file_id, .. } => {
            Failure::Edit(file_id.clone())
        }
        EditorCommand::Read(PageRequest {
            file_id,
            from_line,
            attempt,
            ..
        })
        | EditorCommand::Save(PageRequest {
            file_id,
            from_line,
            attempt,
            ..
        }) => Failure::Read {
            file_id: file_id.clone(),
            from_line: *from_line,
            attempt: *attempt,
            reason: reason.to_owned(),
        },
        EditorCommand::ReadDisk(request) => Failure::Disk {
            request: request.clone(),
            reason: Some(reason.to_owned()),
        },
        EditorCommand::Open { workspace_id, .. } => Failure::OpenFailed(workspace_id.clone()),
        EditorCommand::Keep { file_id, .. } => Failure::Choice {
            file_id: file_id.clone(),
            stale: false,
        },
        EditorCommand::Tabs {
            workspace_id,
            attempt,
        } => Failure::Tabs {
            workspace_id: workspace_id.clone(),
            attempt: *attempt,
            reason: reason.to_owned(),
        },
        EditorCommand::List {
            workspace_id, path, ..
        } => Failure::List {
            workspace_id: workspace_id.clone(),
            path: path.clone(),
        },
        _ => return None,
    };
    Some(Event::Editor(EditorEvent::Failed(failure)))
}

/// Asks the engine to save the file now, then reads `page` until the file is no longer dirty
/// or the engine says why it cannot be saved (`saveFailure` of the document). The page read
/// at that moment is the answer: saved, or still unsaved with the reason. A save that takes
/// longer than the wait is neither: the engine goes on, and `file.saved` or
/// `file.save_failed` tells how it ended.
fn save(rpc: &Rpc, page: &PageRequest) -> Result<Event> {
    rpc.call(&Request::FileSave(FileSaveParams {
        file_id: page.file_id.clone(),
        keep: None,
        base_revision: None,
        disk_revision: None,
    }))?;
    let mut attempt = 0;
    loop {
        let result = rpc.call(&Request::FileRead(read(page)))?;
        let read: FileReadResult = serde_json::from_value(result)?;
        attempt += 1;
        let settled = !read.file.dirty || read.save_failure.is_some();
        if settled || attempt == EDITOR_SAVE_ATTEMPTS {
            return Ok(Event::Editor(EditorEvent::Page(Box::new(read))));
        }
        std::thread::sleep(Duration::from_millis(u64::from(EDITOR_SAVE_RETRY_MS)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn author() -> FileAuthor {
        FileAuthor {
            actor: soyeht_protocol::Actor {
                role: soyeht_protocol::Role::HumanLocal,
                client: "desktop".into(),
                device_id: None,
                pane_id: None,
            },
            name: "you".into(),
        }
    }

    #[test]
    fn a_file_is_opened_at_a_line_and_never_asks_for_a_column() {
        let command = EditorCommand::Open {
            workspace_id: "w".into(),
            path: "a.rs".into(),
            preview: false,
            at: Some(TextPosition {
                line: 8,
                column: 200,
            }),
        };
        let Some(Request::FileOpen(params)) = request(&command, &author()) else {
            panic!("no open");
        };
        assert_eq!((params.line, params.column), (Some(8), None));
    }

    #[test]
    fn the_disk_text_of_a_conflict_is_read_from_the_disk_source() {
        let command = EditorCommand::ReadDisk(PageRequest {
            file_id: "f".into(),
            from_line: 40,
            lines: 100,
            attempt: 0,
        });
        let Some(Request::FileRead(params)) = request(&command, &author()) else {
            panic!("no read");
        };
        assert_eq!((params.from_line, params.line_count), (40, 100));
        assert_eq!(params.source, Some(EditorContentSource::Disk));
        assert!(command.is_background() && params.revision.is_none());
    }

    #[test]
    fn a_page_is_read_without_pinning_a_revision() {
        let command = EditorCommand::Read(PageRequest {
            file_id: "f".into(),
            from_line: 40,
            lines: 100,
            attempt: 0,
        });
        let Some(Request::FileRead(params)) = request(&command, &author()) else {
            panic!("no read");
        };
        assert_eq!((params.from_line, params.line_count), (40, 100));
        assert!(params.revision.is_none() && params.source.is_none());
    }

    #[test]
    fn a_save_is_a_command_of_several_requests() {
        let page = PageRequest {
            file_id: "f".into(),
            from_line: 0,
            lines: 10,
            attempt: 0,
        };
        assert!(request(&EditorCommand::Save(page), &author()).is_none());
    }

    #[test]
    fn a_choice_is_one_save_that_names_the_version_it_was_made_on() {
        let command = EditorCommand::Keep {
            file_id: "f".into(),
            keep: FileConflictChoice::Disk,
            disk_revision: "7".into(),
            base_revision: "3".into(),
        };
        let Some(Request::FileSave(params)) = request(&command, &author()) else {
            panic!("no save");
        };
        assert_eq!(params.keep, Some(FileConflictChoice::Disk));
        assert_eq!(params.disk_revision.as_deref(), Some("7"));
        assert_eq!(params.base_revision.as_deref(), Some("3"));
        assert!(
            !command.is_background(),
            "it goes after the writes before it"
        );
    }

    #[test]
    fn a_refused_choice_says_whether_the_disk_changed_again() {
        let command = EditorCommand::Keep {
            file_id: "f".into(),
            keep: FileConflictChoice::Draft,
            disk_revision: "7".into(),
            base_revision: "3".into(),
        };
        let remote = |kind: ErrorKind| {
            Error::Remote(
                serde_json::from_value(serde_json::json!({
                    "code": -32000, "message": "refused", "data": {"kind": kind}
                }))
                .unwrap(),
            )
        };
        let Some(Event::Editor(EditorEvent::Failed(Failure::Choice { stale: true, .. }))) =
            refused(&command, &remote(ErrorKind::StaleVersion))
        else {
            panic!("a changed disk is said in the pane, not on the problem line");
        };
        assert!(refused(&command, &Error::Disconnected).is_none());
        let Some(Event::Editor(EditorEvent::Failed(Failure::Choice { stale: false, .. }))) =
            failure(&command, "away")
        else {
            panic!("no failure");
        };
    }

    #[test]
    fn a_failed_write_is_told_to_the_replica() {
        let command = EditorCommand::Write {
            file_id: "f".into(),
            base: "3".into(),
            edits: Vec::new(),
        };
        let Some(Event::Editor(EditorEvent::Failed(Failure::Edit(file)))) =
            failure(&command, "refused")
        else {
            panic!("no failure");
        };
        assert_eq!(file, "f");
        assert!(
            failure(
                &EditorCommand::Watch {
                    workspace_id: "w".into(),
                    paths: Vec::new()
                },
                "refused"
            )
            .is_none()
        );
    }
}
