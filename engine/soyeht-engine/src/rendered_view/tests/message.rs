//! The message of an agent, typed by the engine with no view of a person to check: the same gate as
//! `pane.view.say` with the foreground program in place of the cursor.

use super::prompt::{ask_about, kind_of};
use super::say::*;
use super::*;
use crate::ports::StorePort;
use crate::rendered_view::say::{Witness, look, type_message};
use soyeht_protocol::ErrorKind;

fn stored(rig: &mut Rig) -> &mut crate::model::StoredPane {
    &mut rig.core.panes.get_mut(&rig.pane).unwrap().stored
}

/// The pane whose harness waits at its prompt, in front in its terminal.
fn waiting() -> (Rig, String, Terminal) {
    let (mut rig, hook, terminal) = started();
    saved(&mut rig);
    terminal.in_front(Some("claude"));
    (rig, hook, terminal)
}

/// Puts the pane in the store, where what a read of its terminal finds is kept with it.
fn saved(rig: &mut Rig) {
    let stored = stored(rig).clone();
    let workspace = soyeht_protocol::Workspace {
        workspace_id: stored.pane.workspace_id.clone(),
        name: "Messages".into(),
        path: "/".into(),
        layout: json!({}),
    };
    StorePort::mutate(&mut rig.core.store, "test", "pane", "seed", |change| {
        change.insert_workspace(&workspace)?;
        crate::panes::persist_new_pane(change, &stored, None)?;
        Ok((json!({}), Vec::new()))
    })
    .unwrap();
}

/// Types `text` as far as the first write: its terminal is read before.
fn start(rig: &mut Rig, text: &str, key: &str, witness: Witness) -> Result<Outcome> {
    let pane = rig.pane.clone();
    match type_message(&mut rig.core, &pane, text, key, witness)? {
        Outcome::Offload(read) => read.into_parts().1()(&mut rig.core),
        outcome => Ok(outcome),
    }
}

/// The launch gave the harness of the pane no hook of its questions.
fn without_question_hooks(rig: &mut Rig) {
    let pane = rig.pane.clone();
    let session = rig.core.terminal_harnesses.get_mut(&pane).unwrap();
    session.question_hooks = false;
}

/// A look at the screen, now, that found the empty prompt.
fn empty_prompt(rig: &Rig) -> Witness {
    Witness::EmptyPrompt(look(&rig.core, &rig.pane).unwrap())
}

/// What typing `text` is answered with, its writes made.
fn message(rig: &mut Rig, text: &str, key: &str) -> Result<Value> {
    message_with(rig, text, key, Witness::NoMatcher)
}

fn message_with(rig: &mut Rig, text: &str, key: &str, witness: Witness) -> Result<Value> {
    let outcome = match start(rig, text, key, witness)? {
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
    prompt_sent(&mut rig, &hook);
    turn_ends(&mut rig, &hook);
    message(&mut rig, "next", "k-2").unwrap();
    assert_eq!(terminal.typed(), typed + &entered("next"));
}

#[test]
fn each_condition_that_does_not_hold_refuses_the_message_and_types_nothing() {
    type Broken = fn(&mut Rig, &str, &Terminal);
    let cases: [(&str, Broken, ErrorKind); 10] = [
        (
            "nothing tells the engine its questions",
            |rig, _, _| without_question_hooks(rig),
            ErrorKind::TerminalOnly,
        ),
        (
            "a question is held",
            |rig, hook, _| drop(ask_about(rig, hook, "Bash")),
            ErrorKind::StaleReference,
        ),
        (
            "a prompt was sent",
            |rig, hook, _| prompt_sent(rig, hook),
            ErrorKind::HarnessBusy,
        ),
        (
            "a draft was typed before the turn ended",
            |rig, hook, _| {
                let pane = rig.pane.clone();
                crate::rendered_view::input_sent(&mut rig.core, &pane, &STANDARD.encode("dr"));
                turn_ends(rig, hook);
            },
            ErrorKind::HarnessBusy,
        ),
        (
            "the terminal cannot be read, whatever an earlier read found",
            |rig, _, terminal| {
                message(rig, "", "k-0").unwrap_err();
                assert!(stored(rig).pane.terminal_harness.is_some());
                terminal.in_front(None);
            },
            ErrorKind::HarnessBusy,
        ),
        (
            "an editor took its place since the last read",
            |rig, _, terminal| {
                message(rig, "", "k-0").unwrap_err();
                terminal.in_front(Some("vim"));
            },
            ErrorKind::HarnessBusy,
        ),
        (
            "nothing was told of the screen",
            |rig, _, _| rig.core.rendered_views_mut().screens.clear(),
            ErrorKind::TerminalOnly,
        ),
        (
            "Soyeht did not start the harness",
            |rig, _, _| rig.core.terminal_harnesses.clear(),
            ErrorKind::TerminalOnly,
        ),
        (
            "the process ended",
            |rig, _, _| stored(rig).pane.state = soyeht_protocol::PaneState::Dead,
            ErrorKind::StaleReference,
        ),
        (
            "the pane closed",
            |rig, _, _| stored(rig).closed = true,
            ErrorKind::InvalidParams,
        ),
    ];
    for (name, broken, refused) in cases {
        let (mut rig, hook, terminal) = waiting();
        broken(&mut rig, &hook, &terminal);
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
fn a_look_at_the_screen_decides_whether_or_not_the_hooks_tell_the_questions() {
    for questions in [true, false] {
        let (mut rig, hook, terminal) = waiting();
        if !questions {
            without_question_hooks(&mut rig);
        }
        let not_shown = message_with(&mut rig, "1", "k-1", Witness::NotShown);
        assert_eq!(kind_of(not_shown), ErrorKind::HarnessBusy, "{questions}");
        // Typed since the look: the prompt it saw may hold a draft now.
        let late = empty_prompt(&rig);
        input(&mut rig, b"dr", "draft");
        let refused = message_with(&mut rig, "1", "k-2", late);
        assert_eq!(kind_of(refused), ErrorKind::HarnessBusy, "{questions}");
        assert_eq!(terminal.typed(), "dr", "{questions}");
        // The person deleted it, which no hook says and the screen shows.
        let seen = empty_prompt(&rig);
        message_with(&mut rig, "one", "k-3", seen).unwrap();
        assert_eq!(terminal.typed(), "dr".to_owned() + &entered("one"));

        // It stands in for what the hooks say, never for a question they tell or the program.
        ask_about(&mut rig, &hook, "Bash");
        let seen = empty_prompt(&rig);
        let held = message_with(&mut rig, "1", "k-4", seen);
        assert_eq!(kind_of(held), ErrorKind::StaleReference);
        turn_runs(&mut rig, &hook);
        terminal.in_front(Some("vim"));
        let seen = empty_prompt(&rig);
        let behind = message_with(&mut rig, "1", "k-5", seen);
        assert_eq!(kind_of(behind), ErrorKind::HarnessBusy);
        assert_eq!(terminal.typed(), "dr".to_owned() + &entered("one"));
    }
}

#[test]
fn a_process_the_engine_finds_running_holds_messages_until_a_prompt_or_its_screen_clears_it() {
    let (mut rig, hook, terminal) = waiting();
    // What the engine knows of a screen is in memory, so a restart leaves the pane without it.
    rig.core.rendered_views_mut().screens.clear();
    // Before a hook speaks, one look is not enough: it could be any program that draws a prompt.
    input(&mut rig, b"\x1b[B", "key");
    let seen = empty_prompt(&rig);
    let unheard = message_with(&mut rig, "hi", "k-1", seen);
    assert_eq!(kind_of(unheard), ErrorKind::TerminalOnly);
    // A prompt that was sent with no Enter seen since the restart may have left a draft.
    rig.core.rendered_views_mut().screens.clear();
    prompt_sent(&mut rig, &hook);
    turn_ends(&mut rig, &hook);
    let refused = message(&mut rig, "hi", "k-1");
    assert_eq!(kind_of(refused), ErrorKind::HarnessBusy);
    let left = terminal.typed();
    let seen = empty_prompt(&rig);
    message_with(&mut rig, "hi", "k-1", seen).unwrap();
    assert_eq!(terminal.typed(), left + &entered("hi"));

    let (mut rig, hook, _) = waiting();
    rig.core.rendered_views_mut().screens.clear();
    turn_runs(&mut rig, &hook);
    message(&mut rig, "hi", "k-1").unwrap();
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
        (
            |rig, _| stored(rig).pane.terminal_harness = None,
            "harness_busy",
        ),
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
        let Outcome::Offload(offload) = start(&mut rig, "yes", "k-1", Witness::NoMatcher).unwrap()
        else {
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
        // A shell under the harness's name: a `cat` that is one program with many names (some Linux
        // systems) would not run under it.
        spawn.argv = vec![
            "/bin/bash".into(),
            "-c".into(),
            "stty raw -echo; exec -a claude /bin/bash -c 'cat > typed; :'".into(),
        ];
        spawn.cwd = folder.display().to_string();
        let Response::Instance(instance) = client.request(Request::Spawn(spawn)).unwrap() else {
            panic!("the harness did not start");
        };
        wait_for("the harness did not run", || typed.exists().then_some(()));
        rig.core.link_supervisor(Box::new(client));
        let stored = stored(rig);
        stored.instance_id = Some(instance.instance_id.clone());
        stored.supervisor_id = Some(instance.supervisor_id);
        saved(rig);
        (instance.instance_id, typed)
    }

    #[test]
    fn a_key_that_comes_between_the_paste_and_the_enter_holds_the_enter_back() {
        let folder = crate::test_paths::Folder::new(soyeht_platform::testing::scratch_dir("msg"));
        let mut rig = Rig::read_once();
        let (instance, file) = run(&mut rig, &folder);
        let hook = rig.pane_connection();
        starts(&mut rig, &hook, Some("startup"));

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
        let Outcome::Offload(offload) =
            start(&mut rig, "second", "k-2", Witness::NoMatcher).unwrap()
        else {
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
