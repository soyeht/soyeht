//! The sheet of "Move to..." at each of its pages, for the replay that compares the window with the
//! design (`--open move:<page>`), and the computers a replay says the window can reach. The pages
//! are what the carrier would tell the sheet (`Update`), so the replay draws the reducer's own
//! output and no engine moves anything.

use crate::move_ui::{Computer, Computers, MoveUi};
use serde_json::{Value, json};
use soyeht_client::{
    Error,
    attachments::Upload,
    r#move::{Arrival, Cause, Checked, Machine, Outcome, Pause, Refused, Report, Sheet, Update},
};
use soyeht_protocol::{
    MoveFinding, MovePeer, MovePhase, MoveRefusal, MoveSide, MoveWarning, MoveWarningKind, Request,
};
use std::{sync::Arc, time::Duration};

/// What a computer answered to the check of the sheet.
type Answer = Result<Box<Checked>, Box<Outcome>>;

/// An engine the replay reaches nowhere: it answers every request with a lost connection.
struct Silent;

impl Machine for Silent {
    fn call(&self, _: &Request) -> soyeht_client::Result<Value> {
        Err(Error::Disconnected)
    }
    fn upload(&self, _: &Request, _: &Upload) -> soyeht_client::Result<Value> {
        Err(Error::Disconnected)
    }
    fn download(&self, _: &Request) -> soyeht_client::Result<(Value, Vec<u8>)> {
        Err(Error::Disconnected)
    }
    fn capabilities(&self) -> Vec<Value> {
        vec![json!("session-move")]
    }
    fn next_update(&self, _: &str, _: Duration) -> Option<soyeht_protocol::MoveUpdatedEvent> {
        None
    }
    fn prepared_manifest(&self, _: &str) -> Option<soyeht_protocol::MoveManifest> {
        None
    }
}

fn computer(peer: &Value) -> Option<Computer> {
    Some(Computer {
        peer: MovePeer {
            engine_id: peer["engineId"].as_str()?.to_owned(),
            name: peer["name"].as_str()?.to_owned(),
        },
        machine: Arc::new(Silent),
    })
}

/// The computers of the fixture's `computers`: this one and the others.
pub(crate) fn computers(fixture: &Value) -> Computers {
    let section = &fixture["computers"];
    Computers {
        this: computer(&section["this"]),
        others: section["others"]
            .as_array()
            .map(|others| others.iter().filter_map(computer).collect())
            .unwrap_or_default(),
    }
}

/// What a computer says of a session it can take: the summary, the warning and the projects.
fn checked(workspaces: Value) -> Option<Box<Checked>> {
    let summary = json!({
        "branch": "feat/move-sheet", "head": "a1b2c3d", "repoKey": "github.com/soyeht/soyeht",
        "origin": "https://github.com/soyeht/soyeht", "changedFiles": 7, "newFiles": 2,
        "leftBehind": {
            "ignored": 41,
            "large": {"names": ["models/weights.bin"], "count": 1},
            "secret": {"names": [".env.local"], "count": 1},
        },
        "estimatedBytes": "2400000", "harness": "registry.claude-acp",
        "turnRunning": true, "nativeLikely": false,
    });
    let target = json!({
        "ready": true, "refusals": [], "workspaces": workspaces, "otherOrigins": [],
    });
    let (Ok(summary), Ok(target)) = (
        serde_json::from_value(summary),
        serde_json::from_value(target),
    ) else {
        return None;
    };
    Some(Box::new(Checked {
        summary,
        warnings: vec![MoveWarning {
            kind: MoveWarningKind::FolderShared,
            subject: None,
            original: None,
        }],
        target,
    }))
}

fn workspace(id: &str, name: &str, folder: &str) -> Value {
    json!({
        "workspaceId": id, "name": name, "folder": folder, "trust": "trusted",
        "harness": "ready", "origin": "https://github.com/soyeht/soyeht",
    })
}

fn refusal(reason: MoveRefusal) -> Box<Outcome> {
    Box::new(Outcome::Refused(Refused {
        side: MoveSide::Target,
        findings: vec![MoveFinding {
            reason,
            subject: None,
            size: None,
            limit: None,
        }],
    }))
}

/// The sheet of `page` over three computers: one ready, one that refuses, one that did not answer.
/// `None` for a page the replay does not know.
pub(crate) fn sheet(page: &str, pane_name: &str) -> Option<MoveUi> {
    let computers = [
        ("e-studio".to_owned(), "Studio".to_owned()),
        ("e-server".to_owned(), "Server".to_owned()),
        ("e-nas".to_owned(), "Home server".to_owned()),
    ];
    let mut sheet = Sheet::new("claude", "Claude", &computers);
    if page == "checking" {
        return Some(MoveUi::shown(sheet, pane_name));
    }
    let answers: [(usize, Answer); 3] = [
        (
            0,
            checked(json!([
                workspace("ws-studio", "soyeht", "/Users/dev/code/soyeht"),
                workspace(
                    "ws-studio-2",
                    "soyeht (docs)",
                    "/Users/dev/code/soyeht-docs"
                ),
            ]))
            .ok_or_else(|| refusal(MoveRefusal::TooLarge)),
        ),
        (1, Err(refusal(MoveRefusal::HarnessNeedsLogin))),
        (
            2,
            Err(Box::new(Outcome::Stopped {
                cause: Cause::NotCommitted,
                try_again: true,
            })),
        ),
    ];
    for (index, answer) in answers {
        sheet.apply(Update::Checked { index, answer });
    }
    let ended = |outcome| Update::Ended { index: 0, outcome };
    match page {
        "ready" => sheet.stop_turn = true,
        "moving" | "stopped" | "paused" | "done" => {
            sheet.stop_turn = true;
            sheet.begin();
            sheet.apply(Update::Report {
                index: 0,
                report: Report::Move("move-1".to_owned()),
            });
            for report in [
                Report::Phase(MovePhase::Sending),
                Report::Sent {
                    done: 12_000_000,
                    total: 40_000_000,
                },
            ] {
                sheet.apply(Update::Report { index: 0, report });
            }
            match page {
                "stopped" => sheet.apply(ended(Outcome::Stopped {
                    cause: Cause::ChangedSinceCapture,
                    try_again: true,
                })),
                "paused" => sheet.apply(ended(Outcome::Paused(Pause::Nowhere))),
                "done" => sheet.apply(ended(Outcome::Moved(Box::new(Arrival {
                    warnings: vec![MoveWarning {
                        kind: MoveWarningKind::ModelNotOffered,
                        subject: None,
                        original: None,
                    }],
                    ..Arrival::default()
                })))),
                _ => {}
            }
        }
        _ => return None,
    }
    Some(MoveUi::shown(sheet, pane_name))
}
