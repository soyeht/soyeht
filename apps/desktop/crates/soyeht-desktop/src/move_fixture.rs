//! The sheet of "Move to..." at each of its pages, for the replay that compares the window with the
//! design (`--open move:<page>`), and the machines a replay says the window has. The pages
//! are what the carrier would tell the sheet (`Update`), so the replay draws the reducer's own
//! output and no engine moves anything.

use crate::fixture::unreached_engine;
use serde_json::{Value, json};
use soyeht_client::r#move::{
    Arrival, Cause, Checked, Outcome, Pause, Refused, Report, Sheet, Update,
};
use soyeht_client::{
    machines::{MachineId, Route, Set, Target},
    r#move::Held,
};
use soyeht_protocol::{
    EngineCapability, MoveFinding, MovePhase, MoveRefusal, MoveSide, MoveWarning, MoveWarningKind,
};

/// What a computer answered to the check of the sheet.
type Answer = Result<Box<Checked>, Box<Outcome>>;

/// What the engine of a computer lists for the move of a session, as the wire writes it.
fn offered() -> Value {
    serde_json::to_value(EngineCapability::SessionMove).unwrap_or_default()
}

/// Puts the machines of the fixture's `computers` in the set: this one's engine, which `set` has,
/// and the others beside it. Every one of them offers the move and none answers.
pub(crate) fn add_computers(set: &mut Set, computers: &Value) {
    let named = |set: &Set, id: &MachineId, peer: &Value| {
        if let (Some(engine_id), Some(name)) = (peer["engineId"].as_str(), peer["name"].as_str()) {
            set.replay_engine(id, (engine_id, name), vec![offered()]);
        }
    };
    named(set, &MachineId::local(), &computers["this"]);
    for peer in computers["others"].as_array().into_iter().flatten() {
        let (Some(name), Some(target)) = (peer["name"].as_str(), Target::parse("replay@machine"))
        else {
            continue;
        };
        // It says nothing: its events end at once.
        let (_, silent) = async_channel::unbounded();
        let reached = (unreached_engine(), silent);
        let id = set.replay_beside(name, Route::Ssh { target }, reached);
        named(set, &id, peer);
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
pub(crate) fn sheet(page: &str, pane_name: &str) -> Option<Held> {
    let computers = [
        ("e-studio".to_owned(), "Studio".to_owned()),
        ("e-server".to_owned(), "Server".to_owned()),
        ("e-nas".to_owned(), "Home server".to_owned()),
    ];
    let mut sheet = Sheet::new("claude", "This laptop", "Claude", &computers);
    if page == "checking" {
        return Some(Held::shown(sheet, pane_name));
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
        "moving" | "refused" | "stopped" | "paused" | "done" => {
            // The refusal is the answer to a move asked while the turn runs and was not stopped.
            sheet.stop_turn = page != "refused";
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
                "refused" => sheet.apply(ended(Outcome::Refused(Refused {
                    side: MoveSide::Source,
                    findings: vec![MoveFinding {
                        reason: MoveRefusal::TurnRunning,
                        subject: None,
                        size: None,
                        limit: None,
                    }],
                }))),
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
    Some(Held::shown(sheet, pane_name))
}
