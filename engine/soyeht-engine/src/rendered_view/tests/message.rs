//! The message of an agent, typed by the engine with no view of a person to check: the same gate as
//! `pane.view.say` with the foreground program in place of the cursor.

use super::prompt::{ask_about, kind_of};
use super::say::*;
use super::*;
use crate::rendered_view::say::type_message;
use soyeht_protocol::{ErrorKind, TerminalHarness};

const CLAUDE: &str = "registry.claude-acp";

/// The last look at the terminal found `harness` in its foreground, or none.
fn in_front(rig: &mut Rig, harness: Option<&str>) {
    let pane = rig.pane.clone();
    let stored = &mut rig.core.panes.get_mut(&pane).unwrap().stored;
    stored.pane.terminal_harness = harness.map(|id| TerminalHarness {
        id: id.into(),
        name: "Harness".into(),
        version: None,
    });
}

/// The pane whose harness waits at its prompt, in front in its terminal.
fn waiting() -> (Rig, String, Terminal) {
    let (mut rig, hook, terminal) = started();
    in_front(&mut rig, Some(CLAUDE));
    (rig, hook, terminal)
}

fn start(rig: &mut Rig, text: &str, key: &str) -> Result<Outcome> {
    let pane = rig.pane.clone();
    type_message(&mut rig.core, &pane, text, key)
}

/// What typing `text` is answered with, its writes made.
fn message(rig: &mut Rig, text: &str, key: &str) -> Result<Value> {
    let outcome = match start(rig, text, key)? {
        Outcome::Offload(offload) => offload.run_inline(&mut rig.core)?,
        outcome => outcome,
    };
    Ok(answered(outcome))
}

#[test]
fn a_message_of_an_agent_is_typed_whole_and_once_for_its_key() {
    let (mut rig, hook, terminal) = waiting();
    let text = "[a \u{2192} b]\nyes\u{1b}[201~\r";
    let typed = entered("[a \u{2192} b]\nyes[201~");
    let sent = message(&mut rig, text, "k-1").unwrap();
    assert_eq!(
        sent,
        json!({"acceptedBytes": typed.len(), "complete": true})
    );
    assert_eq!(message(&mut rig, text, "k-1").unwrap(), sent);
    rig.core.flush_all_input_receipts().unwrap();
    assert_eq!(message(&mut rig, text, "k-1").unwrap(), sent);
    let reused = message(&mut rig, "another", "k-1");
    assert_eq!(kind_of(reused), ErrorKind::IdempotencyConflict);
    assert_eq!(terminal.typed(), typed);
    // The next one waits for the turn of this one, which the harness says was sent.
    assert_eq!(
        kind_of(message(&mut rig, "next", "k-2")),
        ErrorKind::HarnessBusy
    );
    turn_ends(&mut rig, &hook);
    assert_eq!(
        kind_of(message(&mut rig, "next", "k-2")),
        ErrorKind::HarnessBusy
    );
    turn_runs(&mut rig, &hook);
    message(&mut rig, "next", "k-2").unwrap();
    assert_eq!(terminal.typed(), typed + &entered("next"));
}

#[test]
fn each_condition_that_does_not_hold_refuses_the_message_and_types_nothing() {
    type Broken = fn(&mut Rig, &str);
    let cases: [(&str, Broken, ErrorKind); 11] = [
        (
            "a question is held",
            |rig, hook| drop(ask_about(rig, hook, "Bash")),
            ErrorKind::StaleReference,
        ),
        (
            "a prompt was sent",
            |rig, hook| prompt_sent(rig, hook),
            ErrorKind::HarnessBusy,
        ),
        (
            "a tool ran",
            |rig, hook| hook_says(rig, hook, json!({"tool": "Bash", "summary": "ls"})),
            ErrorKind::HarnessBusy,
        ),
        (
            "the session was resumed",
            |rig, hook| starts(rig, hook, Some("resume")),
            ErrorKind::HarnessBusy,
        ),
        (
            "a draft was typed before the turn ended",
            |rig, hook| {
                let pane = rig.pane.clone();
                crate::rendered_view::input_sent(&mut rig.core, &pane, &STANDARD.encode("dr"));
                turn_ends(rig, hook);
            },
            ErrorKind::HarnessBusy,
        ),
        (
            "nobody looked at the terminal",
            |rig, _| in_front(rig, None),
            ErrorKind::HarnessBusy,
        ),
        (
            "another harness is in front",
            |rig, _| in_front(rig, Some("registry.codex-acp")),
            ErrorKind::HarnessBusy,
        ),
        (
            "nothing was told of the screen",
            |rig, _| rig.core.rendered_views_mut().screens.clear(),
            ErrorKind::TerminalOnly,
        ),
        (
            "Soyeht did not start the harness",
            |rig, _| rig.core.terminal_harnesses.clear(),
            ErrorKind::TerminalOnly,
        ),
        (
            "the process ended",
            |rig, _| {
                let pane = rig.pane.clone();
                rig.core.panes.get_mut(&pane).unwrap().stored.pane.state =
                    soyeht_protocol::PaneState::Dead;
            },
            ErrorKind::StaleReference,
        ),
        (
            "the pane closed",
            |rig, _| {
                let pane = rig.pane.clone();
                rig.core.panes.get_mut(&pane).unwrap().stored.closed = true;
            },
            ErrorKind::InvalidParams,
        ),
    ];
    for (name, broken, refused) in cases {
        let (mut rig, hook, terminal) = waiting();
        broken(&mut rig, &hook);
        assert_eq!(kind_of(message(&mut rig, "1", "k-1")), refused, "{name}");
        assert_eq!(terminal.typed(), "", "{name}");
    }

    let (mut rig, _, terminal) = waiting();
    let chunk = soyeht_protocol::client_policy::TERMINAL_INPUT_CHUNK_BYTES;
    for text in [" \u{3}\n".to_owned(), "x".repeat(chunk - pasted("").len())] {
        let refused = message(&mut rig, &text, "k-1");
        assert_eq!(kind_of(refused), ErrorKind::InvalidParams);
    }
    assert_eq!(terminal.typed(), "");
}

#[test]
fn what_happens_before_the_enter_of_an_agents_message_holds_it_back() {
    type Event = fn(&mut Rig, &str);
    let cases: [(Event, &str); 4] = [
        (
            |rig, hook| drop(ask_about(rig, hook, "Bash")),
            "stale_reference",
        ),
        (|rig, hook| turn_runs(rig, hook), "harness_busy"),
        (|rig, _| in_front(rig, None), "harness_busy"),
        (
            |rig, _| {
                let key = json!({"paneId": rig.pane, "bytes": STANDARD.encode("x"),
                    "idempotencyKey": "key"});
                drop(begin(rig, "pane.input", key));
            },
            "harness_busy",
        ),
    ];
    for (event, refused) in cases {
        let (mut rig, hook, terminal) = waiting();
        let Outcome::Offload(offload) = start(&mut rig, "yes", "k-1").unwrap() else {
            panic!("the message was answered without being typed");
        };
        let apply = work(offload);
        event(&mut rig, &hook);
        let result = answered(apply(&mut rig));
        assert_eq!(
            result,
            json!({"acceptedBytes": pasted("yes").len(), "complete": false, "refused": refused})
        );
        assert_eq!(message(&mut rig, "yes", "k-1").unwrap(), result);
        assert_eq!(terminal.typed(), pasted("yes"), "no Enter");
    }
}

/// The engine's own supervisor on a thread, a real terminal, and a stand-in harness in it that
/// keeps the bytes it is typed.
#[cfg(unix)]
mod terminal {
    use super::*;
    use crate::ports::StorePort;
    use soyeht_protocol::profile::PTYD_SOCKET;
    use soyeht_ptyd::{
        client::Client,
        wire::{Request, Response},
    };
    use std::time::{Duration, Instant};

    fn wait_for<T>(what: &str, mut found: impl FnMut() -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(found) = found() {
                return found;
            }
            assert!(Instant::now() < deadline, "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// The program the pane runs, by the name the harness is started with, and the file with what
    /// it was typed.
    fn run(rig: &mut Rig, folder: &std::path::Path) -> (String, PathBuf) {
        let served = folder.to_owned();
        std::thread::spawn(move || soyeht_ptyd::server::run(&served).map_err(drop));
        let socket = folder.join(PTYD_SOCKET);
        let mut client = wait_for("the supervisor did not listen", || {
            Client::connect(&socket, 1).ok()
        });
        let typed = folder.join("typed");
        let mut spawn = crate::test_panes::pty_spawn("message");
        spawn.argv = vec![
            "/bin/bash".into(),
            "-c".into(),
            format!(
                "PATH=/usr/bin:/bin; stty raw -echo; exec -a claude cat > '{}'",
                typed.display()
            ),
        ];
        let Response::Instance(instance) = client.request(Request::Spawn(spawn)).unwrap() else {
            panic!("the harness did not start");
        };
        wait_for("the harness did not run", || typed.exists().then_some(()));
        rig.core.link_supervisor(Box::new(client));
        let pane = rig.pane.clone();
        let stored = &mut rig.core.panes.get_mut(&pane).unwrap().stored;
        stored.instance_id = Some(instance.instance_id.clone());
        stored.supervisor_id = Some(instance.supervisor_id);
        // What the last scan found is saved with the pane, so the store has to hold it.
        let stored = stored.clone();
        let workspace = soyeht_protocol::Workspace {
            workspace_id: stored.pane.workspace_id.clone(),
            name: "Messages".into(),
            path: folder.display().to_string(),
            layout: json!({}),
        };
        StorePort::mutate(&mut rig.core.store, "test", "pane", "seed", |change| {
            change.insert_workspace(&workspace)?;
            crate::panes::persist_new_pane(change, &stored, None)?;
            Ok((json!({}), Vec::new()))
        })
        .unwrap();
        (instance.instance_id, typed)
    }

    /// The engine looks at the foreground program until it finds the harness.
    fn look(rig: &mut Rig) {
        let pane = rig.pane.clone();
        wait_for("the harness was not seen in front", || {
            rig.core.foreground_mut().note_output(&pane);
            rig.advance(60_000);
            rig.core.advance_foreground().unwrap();
            let seen = &rig.core.panes[&pane].stored.pane.terminal_harness;
            seen.as_ref()
                .is_some_and(|seen| seen.id == CLAUDE)
                .then_some(())
        });
    }

    #[test]
    fn a_key_that_comes_between_the_paste_and_the_enter_holds_the_enter_back() {
        let folder = crate::test_paths::Folder::new(soyeht_platform::testing::scratch_dir("msg"));
        let mut rig = Rig::read_once();
        let (instance, file) = run(&mut rig, &folder);
        let hook = rig.pane_connection();
        starts(&mut rig, &hook, Some("startup"));
        assert_eq!(
            kind_of(message(&mut rig, "early", "k-0")),
            ErrorKind::HarnessBusy
        );
        look(&mut rig);

        let got = |expected: &str| {
            wait_for("the terminal did not get the bytes", || {
                let got = std::fs::read(&file).unwrap();
                (got.len() >= expected.len()).then_some(got)
            })
        };
        message(&mut rig, "first", "k-1").unwrap();
        let mut expected = entered("first");
        assert_eq!(got(&expected), expected.as_bytes());

        turn_runs(&mut rig, &hook);
        let Outcome::Offload(offload) = start(&mut rig, "second", "k-2").unwrap() else {
            panic!("the message was answered without being typed");
        };
        let apply = work(offload);
        let key = json!({"paneId": rig.pane, "bytes": STANDARD.encode("x"),
            "idempotencyKey": "key"});
        let typed = begin(&mut rig, "pane.input", key);
        let result = answered(apply(&mut rig));
        assert_eq!(result["refused"], "harness_busy", "{result}");
        typed.run_inline(&mut rig.core).unwrap();
        expected += &(pasted("second") + "x");
        assert_eq!(got(&expected), expected.as_bytes());

        // Both are in the input line now, through the end of a turn.
        turn_ends(&mut rig, &hook);
        assert_eq!(
            kind_of(message(&mut rig, "third", "k-3")),
            ErrorKind::HarnessBusy
        );
        rig.core
            .pty_request(Request::Close {
                instance_id: instance,
            })
            .unwrap();
        assert_eq!(got(&expected), expected.as_bytes(), "no Enter");
    }
}
