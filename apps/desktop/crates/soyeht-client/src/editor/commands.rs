//! What the editor asks of the engine, the typed requests that carry it out, and what the
//! engine's answers tell the replica.

use super::refusal::{self, Refusal};
use crate::{Error, Result, commands::key, event::Event, rpc::Rpc};
use serde_json::Value;
use soyeht_platform::log;
use soyeht_protocol::{
    EditorTabsListParams, EditorTabsListResult, ErrorKind, FileAuthor, FileFindDirection,
    FileFindParams, FileFindQuery, FileFindResult, FileOpenParams, FileOpenResult, FileReadParams,
    FileReadResult, FileSaveParams, FileUndoParams, FileUndoResult, FileWriteParams,
    FileWriteResult, ProjectTreeListParams, ProjectTreeListResult, ProjectTreeWatchParams, Request,
    TextEdit, TextPosition,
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
    /// Makes the tab of a file permanent, as an open that is not a preview does. Its answer
    /// is not taken: nothing is selected, no page changes and no jump is made.
    Pin { workspace_id: String, path: String },
    /// Read the lines of a page.
    Read(PageRequest),
    /// Reads the engine's text for a discard the person answered for; `ask` names that answer,
    /// so that no other page is taken for its.
    Current { page: PageRequest, ask: u64 },
    /// Make edits to the revision `base`: the engine refuses them when the file moved on.
    Write {
        file_id: String,
        base: String,
        edits: Vec<TextEdit>,
        /// The idempotency key of these edits: sent again, they are made once.
        key: String,
        /// Numbers the send, for its failure to name it.
        send: u64,
        /// The text is shown in a writing document's field, whose line says only that the file
        /// changed under it.
        writing: bool,
        /// A try before this one already failed in a way that would come again, and was said.
        told: bool,
        /// How long to wait before it is sent: a write that got no answer is not sent again at
        /// once.
        after: Duration,
    },
    /// Undo (or redo) the newest edit the engine recorded, then read the page again.
    Replay {
        file_id: String,
        base: String,
        redo: bool,
    },
    /// Read the page until the engine has saved the file.
    Save(PageRequest),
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
        /// Which view of the tree this listing was asked for; an answer to another view is
        /// dropped.
        view: u64,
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
    /// Whether the pane of the file says what `error` did to a write: the edits are kept and sent
    /// again, or the pane's line says why the engine refused them.
    pub(crate) fn failure_is_shown_by_the_pane(&self, error: &Error) -> bool {
        let Self::Write { writing, told, .. } = self else {
            return false;
        };
        match Unsent::of(error) {
            Unsent::Disconnected | Unsent::Late => true,
            Unsent::Refused(because) => !writing || because == Because::FileChanged,
            Unsent::Recurring => {
                *told || matches!(error, Error::Io(_) | Error::TerminalNotTakingInput)
            }
        }
    }

    /// The wait before the command is sent, when it has one.
    pub(crate) fn delay(&self) -> Option<Duration> {
        match self {
            Self::Write { after, .. } if !after.is_zero() => Some(*after),
            _ => None,
        }
    }

    /// Fetches that nothing waits on: they run apart from the writes that carry the typing.
    pub fn is_background(&self) -> bool {
        matches!(
            self,
            Self::Read(_)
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
    /// A write the engine did not take, or did not answer.
    Write {
        file_id: String,
        send: u64,
        why: Unsent,
        /// What the engine or the client said of it.
        reason: String,
    },
    /// The read a discard waited for did not come.
    Current {
        file_id: String,
        from_line: u32,
        ask: u64,
    },
    /// An undo or redo that did not come through: the page is read again.
    Replay(String),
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
    List {
        workspace_id: String,
        path: String,
        view: u64,
    },
    /// An open that failed for a reason other than a refusal as text: it is the problem banner's,
    /// and an earlier refusal of the workspace no longer describes what the person tried.
    OpenFailed(String),
    /// A file the engine refused to open as text: its pane says why (`refusal`).
    Refused {
        workspace_id: String,
        refusal: Refusal,
    },
    /// A search of the find bar that was refused or got no answer: the bar says why.
    Find {
        file_id: String,
        seq: u64,
        reason: String,
    },
}

/// What the engine's refusal of an edit means for sending it again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Because {
    /// The file is no longer the text the edits were typed on.
    FileChanged,
    /// The file is not there.
    FileGone,
    /// Anything else, as a full disk: the same edits may be taken later.
    Other,
}

/// Why a write is still unsent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unsent {
    /// The engine answered that it will not take these edits.
    Refused(Because),
    /// The connection is gone: the next one takes them.
    Disconnected,
    /// No answer came, or the request could not be queued: they are sent again shortly.
    Late,
    /// The same request would likely get the same again at once: a connection that fails as it is
    /// written to, an answer this client cannot read, or a request it does not make of this
    /// engine. Each try waits longer than the one before.
    Recurring,
}

impl Unsent {
    pub(crate) fn of(error: &Error) -> Self {
        match error {
            Error::Remote(refusal) => Self::Refused(match refusal.data.kind {
                ErrorKind::StaleVersion => Because::FileChanged,
                ErrorKind::NotFound => Because::FileGone,
                _ => Because::Other,
            }),
            Error::Disconnected => Self::Disconnected,
            Error::Json(_)
            | Error::Protocol(_)
            | Error::Invalid(_)
            | Error::Pairing(_)
            | Error::NotOffered(_)
            | Error::Io(_)
            | Error::TerminalNotTakingInput => Self::Recurring,
            Error::Timeout(_) | Error::Busy => Self::Late,
        }
    }
}

/// What the engine told the editor, in the order it happened.
#[derive(Debug, Clone)]
pub enum EditorEvent {
    Opened(Box<FileOpenResult>),
    Page(Box<FileReadResult>),
    /// The page a discard asked for.
    Current {
        ask: u64,
        read: Box<FileReadResult>,
    },
    Written {
        file_id: String,
        /// The idempotency key of the write.
        key: String,
        result: Box<FileWriteResult>,
    },
    Replayed {
        file_id: String,
        result: Box<FileUndoResult>,
    },
    Tabs(EditorTabsListResult),
    /// A folder listing, with the view of the tree it was asked for (none when nobody asked).
    Listed {
        view: Option<u64>,
        listing: Box<ProjectTreeListResult>,
    },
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
        EditorCommand::Pin { workspace_id, path } => Request::FileOpen(FileOpenParams {
            workspace_id: workspace_id.clone(),
            path: path.clone(),
            line: None,
            column: None,
            preview: None,
            idempotency_key: key(),
        }),
        EditorCommand::Read(page) | EditorCommand::Current { page, .. } => {
            Request::FileRead(read(page))
        }
        EditorCommand::Write {
            file_id,
            base,
            edits,
            key,
            ..
        } => Request::FileWrite(FileWriteParams {
            file_id: file_id.clone(),
            base_revision: base.clone(),
            edits: edits.clone(),
            author: author.clone(),
            idempotency_key: key.clone(),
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
        EditorCommand::Tabs { workspace_id, .. } => Request::EditorTabsList(EditorTabsListParams {
            workspace_id: workspace_id.clone(),
        }),
        EditorCommand::List {
            workspace_id,
            path,
            show_ignored,
            ..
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
        Some(request) => match rpc.call(&request) {
            // The person asked for nothing: a pin that fails is logged, and the write behind it
            // says what becomes of the text.
            Err(error) if matches!(command, EditorCommand::Pin { .. }) => {
                log::failure("desktop.preview_not_pinned", &error);
                Ok(None)
            }
            answer => outcome(command, answer?),
        },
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
        EditorCommand::Current { ask, .. } => EditorEvent::Current {
            ask: *ask,
            read: Box::new(serde_json::from_value(result)?),
        },
        EditorCommand::Write { file_id, key, .. } => EditorEvent::Written {
            file_id: file_id.clone(),
            key: key.clone(),
            result: Box::new(serde_json::from_value(result)?),
        },
        EditorCommand::Replay { file_id, .. } => EditorEvent::Replayed {
            file_id: file_id.clone(),
            result: Box::new(serde_json::from_value(result)?),
        },
        EditorCommand::Tabs { .. } => EditorEvent::Tabs(serde_json::from_value(result)?),
        EditorCommand::List { view, .. } => EditorEvent::Listed {
            view: Some(*view),
            listing: Box::new(serde_json::from_value(result)?),
        },
        EditorCommand::Pin { .. } | EditorCommand::Watch { .. } => return Ok(None),
        EditorCommand::Find { seq, file_id, .. } => EditorEvent::Found {
            seq: *seq,
            file_id: file_id.clone(),
            result: serde_json::from_value(result)?,
        },
    };
    Ok(Some(Event::Editor(event)))
}

/// What the replica learns when an open of a file fails because the engine refused it as text:
/// the editor says why, and the problem banner stays closed.
pub(crate) fn refused(command: &EditorCommand, error: &Error) -> Option<Event> {
    let EditorCommand::Open {
        workspace_id, path, ..
    } = command
    else {
        return None;
    };
    let text = refusal::of_error(error)?;
    Some(Event::Editor(EditorEvent::Failed(Failure::Refused {
        workspace_id: workspace_id.clone(),
        refusal: Refusal {
            path: path.clone(),
            text,
        },
    })))
}

/// What the replica learns when `command` fails for `error`, so that it does not wait for an
/// answer.
pub(crate) fn failure(command: &EditorCommand, error: &Error) -> Option<Event> {
    let reason = error.to_string();
    let failure = match command {
        EditorCommand::Write { file_id, send, .. } => Failure::Write {
            file_id: file_id.clone(),
            send: *send,
            why: Unsent::of(error),
            reason,
        },
        EditorCommand::Replay { file_id, .. } => Failure::Replay(file_id.clone()),
        EditorCommand::Current { page, ask } => Failure::Current {
            file_id: page.file_id.clone(),
            from_line: page.from_line,
            ask: *ask,
        },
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
            reason,
        },
        EditorCommand::Open { workspace_id, .. } => Failure::OpenFailed(workspace_id.clone()),
        EditorCommand::Tabs {
            workspace_id,
            attempt,
        } => Failure::Tabs {
            workspace_id: workspace_id.clone(),
            attempt: *attempt,
            reason,
        },
        EditorCommand::List {
            workspace_id,
            path,
            view,
            ..
        } => Failure::List {
            workspace_id: workspace_id.clone(),
            path: path.clone(),
            view: *view,
        },
        EditorCommand::Find { seq, file_id, .. } => Failure::Find {
            file_id: file_id.clone(),
            seq: *seq,
            reason,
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
    fn a_tab_is_pinned_by_an_open_that_is_no_preview_and_its_answer_is_not_taken() {
        let command = EditorCommand::Pin {
            workspace_id: "w".into(),
            path: "a.rs".into(),
        };
        assert!(matches!(
            request(&command, &author()),
            Some(Request::FileOpen(open))
                if open.path == "a.rs" && open.preview.is_none() && open.line.is_none()
        ));
        assert!(matches!(outcome(&command, Value::Null), Ok(None)));
        assert!(failure(&command, &Error::Disconnected).is_none());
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
    fn a_failed_write_is_told_to_the_replica() {
        let mut command = EditorCommand::Write {
            file_id: "f".into(),
            base: "3".into(),
            edits: Vec::new(),
            key: "k".into(),
            send: 4,
            writing: false,
            told: false,
            after: Duration::ZERO,
        };
        let Some(Event::Editor(EditorEvent::Failed(Failure::Write {
            file_id, send, why, ..
        }))) = failure(&command, &Error::Disconnected)
        else {
            panic!("no failure");
        };
        assert_eq!(
            (file_id.as_str(), send, why),
            ("f", 4, Unsent::Disconnected)
        );
        assert_eq!(Unsent::of(&Error::NotOffered("no")), Unsent::Recurring);
        let broken = Error::Io(std::io::Error::from(std::io::ErrorKind::BrokenPipe));
        for error in [&broken, &Error::TerminalNotTakingInput] {
            assert_eq!(Unsent::of(error), Unsent::Recurring);
            assert!(command.failure_is_shown_by_the_pane(error));
        }
        assert!(
            failure(
                &EditorCommand::Watch {
                    workspace_id: "w".into(),
                    paths: Vec::new()
                },
                &Error::Disconnected
            )
            .is_none()
        );
        let unreadable = Error::NotOffered("no");
        assert!(!command.failure_is_shown_by_the_pane(&unreadable));
        if let EditorCommand::Write { told, .. } = &mut command {
            *told = true;
        }
        assert!(command.failure_is_shown_by_the_pane(&unreadable));

        // A writing pane has a line only for a file that changed under it.
        if let EditorCommand::Write { writing, .. } = &mut command {
            *writing = true;
        }
        let stale = crate::testing::refused(ErrorKind::StaleVersion);
        assert!(command.failure_is_shown_by_the_pane(&stale));
        let gone = crate::testing::refused(ErrorKind::NotFound);
        assert!(!command.failure_is_shown_by_the_pane(&gone));
    }
}
