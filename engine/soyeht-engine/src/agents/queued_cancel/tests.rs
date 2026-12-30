use super::*;
use crate::{
    agents::{early_rows, responses},
    core::Core,
    model::StoredPane,
    test_panes,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::json;
use soyeht_protocol::{PromptOrigin, event, method};
use soyeht_ptyd::wire::{Request, Response};
use std::sync::{Arc, Mutex};

const PANE: &str = "agent";

/// An idle agent pane with a session open, a person connected to it, and what its process was sent.
struct Office {
    core: Core,
    folder: std::path::PathBuf,
    connection: String,
    sent: Arc<Mutex<String>>,
}

/// What a person sees once nothing runs.
#[derive(Debug, PartialEq)]
struct Seen {
    state: PaneState,
    phrase: String,
    transcript: Vec<(TranscriptRole, String)>,
    waiting: Vec<String>,
    paused: bool,
    finished_a_turn: bool,
}

impl Office {
    /// Links a supervisor that keeps what the process is sent, and connects a person.
    fn open(mut core: Core, folder: std::path::PathBuf) -> Self {
        let sent = Arc::<Mutex<String>>::default();
        let written = Arc::clone(&sent);
        core.link_supervisor(Box::new(test_panes::Answering(move |request| {
            Ok(match request {
                Request::Input { bytes, .. } => {
                    let bytes = STANDARD.decode(bytes).unwrap();
                    let text = String::from_utf8_lossy(&bytes);
                    written.lock().unwrap().push_str(&text);
                    Response::Accepted { bytes: bytes.len() }
                }
                _ => Response::Ok,
            })
        })));
        let (connection, receiver) = test_panes::handshaken_connection(&mut core);
        std::mem::forget(receiver);
        Self {
            core,
            folder,
            connection,
            sent,
        }
    }

    fn new(messages: &[&str]) -> Self {
        let (core, folder) = test_panes::core_with_agent(&[]);
        let mut office = Self::open(core, folder);
        office.change(|state, _| state.session_id = Some("native".into()));
        for text in messages {
            let params = json!({"paneId":PANE,"text":text,"idempotencyKey":text});
            crate::agents::prompt(&mut office.core, &office.connection, &params, Vec::new())
                .unwrap();
        }
        office
    }

    /// The same, with the engine's own prompt `id` ahead of the messages.
    fn behind(id: &str, messages: &[&str]) -> Self {
        let mut office = Self::new(messages);
        office.change(|state, _| {
            let (text, at) = ("package".to_owned(), "now".to_owned());
            state
                .enqueue_identified(id.into(), text, PromptOrigin::Automatic, at)
                .unwrap();
        });
        office
    }

    /// The engine ends and starts again on what it stored.
    fn restart(self) -> Self {
        let Self { core, folder, .. } = self;
        drop(core);
        let mut core = Core::open(&folder).unwrap();
        core.background = crate::offload::Background::inline();
        Self::open(core, folder)
    }

    fn change(&mut self, change: impl FnOnce(&mut State, &mut StoredPane)) {
        self.step(|state, saved, _| change(state, saved));
    }

    /// A change that also publishes or writes to the transcript.
    fn step(&mut self, step: impl FnOnce(&mut State, &mut StoredPane, &mut Changes)) {
        let mut saved = self.core.pane(PANE).unwrap().stored.clone();
        let mut state = self.core.agent_state(PANE).unwrap();
        let mut changes = Changes::default();
        step(&mut state, &mut saved, &mut changes);
        self.core
            .commit_agent(saved, state, changes, None, json!({}))
            .unwrap();
    }

    fn ask(&mut self, method: &str, mut params: Value) -> Value {
        params["paneId"] = json!(PANE);
        params["idempotencyKey"] = json!(uuid::Uuid::new_v4().to_string());
        self.core
            .agent_method(&self.connection, method, &params)
            .unwrap()
    }

    fn cancel(&mut self) -> Value {
        self.ask(method::PANE_CANCEL, json!({}))
    }

    /// Removes the queued message whose text is `text`.
    fn remove(&mut self, text: &str) {
        let state = self.core.agent_state(PANE).unwrap();
        let mut queue = state.queue.iter();
        let id = queue
            .find(|prompt| prompt.text == text)
            .unwrap()
            .prompt_id
            .clone();
        let answer = self.ask(method::PANE_QUEUE_REMOVE, json!({"promptId":id}));
        assert_eq!(answer["removed"], true);
    }

    /// One step of the agent, and the text of the turn that runs after it.
    fn runs(&mut self) -> Option<String> {
        self.core.advance_pass(PANE).unwrap();
        let state = self.core.agent_state(PANE).unwrap();
        state.active.map(|prompt| prompt.text)
    }

    /// The agent answers the turn it was told to cancel.
    fn agent_confirms(&mut self) {
        self.turn_ends("cancelled");
    }

    fn turn_ends(&mut self, reason: &str) {
        let mut saved = self.core.pane(PANE).unwrap().stored.clone();
        let mut state = self.core.agent_state(PANE).unwrap();
        let mut changes = Changes::default();
        let turn = state.active.as_ref().unwrap().prompt_id.clone();
        responses::prompt_response(
            &self.core.store,
            &mut state,
            &mut saved,
            &turn,
            &mut changes,
            Ok(json!({"stopReason":reason})),
            (self.core.now_ms(), &self.core.timestamp()),
        )
        .unwrap();
        self.core
            .commit_agent(saved, state, changes, None, json!({}))
            .unwrap();
    }

    fn seen(&self) -> Seen {
        let state = self.core.agent_state(PANE).unwrap();
        assert!(state.active.is_none());
        let pane = &self.core.pane(PANE).unwrap().stored.pane;
        let transcript = self.core.store.agent_transcript(PANE, None, 50).unwrap();
        Seen {
            state: pane.state.clone(),
            phrase: pane.phrase.clone(),
            transcript: transcript
                .items
                .into_iter()
                .map(|item| (item.role, item.text))
                .collect(),
            waiting: state.queue.iter().map(|item| item.text.clone()).collect(),
            paused: state.queue_paused,
            finished_a_turn: state.has_finished_turn,
        }
    }

    /// The events of the queue and of the turn published after `since`.
    fn told(&mut self, since: u64) -> Vec<(String, Value)> {
        let (_, events) = self.core.store.replay(since).unwrap();
        let told = [
            event::PANE_QUEUED,
            event::PANE_QUEUE_PAUSED,
            event::PANE_QUEUE_RESUMED,
            event::PANE_TURN_ENDED,
        ];
        events
            .into_iter()
            .filter(|event| told.contains(&event.method.as_str()))
            .map(|event| {
                let shown = ["n", "reason", "stopReason"].map(|key| event.params[key].clone());
                (event.method, json!(shown))
            })
            .collect()
    }

    fn now(&mut self) -> u64 {
        self.core.store.replay(0).unwrap().0
    }

    fn end(self) {
        crate::test_paths::remove_after(self.core, self.folder);
    }
}

/// The turn of the first message begins, is cancelled and is confirmed by the agent; and the same
/// messages cancelled before it begins. Both leave the same, which `check` looks at. The first
/// `automatic` messages are not the person's.
fn same_as_a_cancelled_turn(messages: &[&str], automatic: usize, check: impl FnOnce(&Seen)) {
    let mark = |state: &mut State, _: &mut StoredPane| {
        for prompt in state.queue.iter_mut().take(automatic) {
            prompt.origin = PromptOrigin::Automatic;
        }
    };
    let mut running = Office::new(messages);
    running.change(mark);
    let since = running.now();
    running.core.advance_pass(PANE).unwrap();
    assert!(running.sent.lock().unwrap().contains("session/prompt"));
    assert_eq!(running.cancel()["cancelling"], true);
    running.agent_confirms();

    let mut waiting = Office::new(messages);
    waiting.change(mark);
    let from = waiting.now();
    let state = waiting.core.agent_state(PANE).unwrap();
    let next = &state.queue[state.next_index(false).unwrap()];
    let answer = waiting.cancel();
    assert_eq!(
        answer,
        json!({"paneId":PANE,"promptId":next.prompt_id,"cancelling":true})
    );
    waiting.core.advance_pass(PANE).unwrap();
    assert_eq!(*waiting.sent.lock().unwrap(), "", "the agent was told");

    let seen = waiting.seen();
    assert_eq!(seen, running.seen());
    assert_eq!(waiting.told(from), running.told(since));
    check(&seen);
    running.end();
    waiting.end();
}

#[test]
fn a_prompt_cancelled_before_its_turn_ends_as_a_cancelled_turn_and_never_reaches_the_agent() {
    same_as_a_cancelled_turn(&["first"], 0, |seen| {
        let said = [
            (TranscriptRole::User, "first".to_owned()),
            (TranscriptRole::System, CANCELLED_NOTICE.to_owned()),
        ];
        assert_eq!(seen.transcript, said);
        assert_eq!(seen.state, PaneState::Idle);
        assert!(!seen.paused, "nothing waits, so nothing is held");
    });
}

#[test]
fn a_prompt_behind_the_cancelled_one_is_held_until_the_person_resumes_the_queue() {
    same_as_a_cancelled_turn(&["first", "second"], 0, |seen| {
        assert_eq!(seen.waiting, ["second"]);
        assert!(seen.paused);
    });
}

#[test]
fn the_prompt_the_queue_sends_next_is_the_one_cancelled() {
    same_as_a_cancelled_turn(&["automatic", "the person's"], 1, |seen| {
        assert_eq!(seen.transcript[0].1, "the person's");
        assert_eq!(seen.waiting, ["automatic"]);
    });
    same_as_a_cancelled_turn(&["automatic"], 1, |seen| {
        assert_eq!(seen.transcript[0].1, "automatic");
    });
}

/// A switch gave the message to its new agent, and it came back with the row it has.
#[test]
fn a_prompt_the_transcript_holds_already_gets_no_second_row_when_it_is_cancelled() {
    let mut office = Office::new(&["came back"]);
    office.step(|state, _, changes| {
        let prompt = state.queue[0].clone();
        early_rows::write(state, 1, &prompt, changes).unwrap();
    });

    assert_eq!(office.cancel()["cancelling"], true);

    let said = [
        (TranscriptRole::User, "came back".to_owned()),
        (TranscriptRole::System, CANCELLED_NOTICE.to_owned()),
    ];
    assert_eq!(office.seen().transcript, said);
    office.end();
}

/// The transcript has the prompt of a task from before its turn, because it waited for sign-in or a
/// switch carried it, and the person takes the task away.
#[test]
fn a_prompt_stopped_while_it_waits_leaves_no_row_that_a_later_one_takes_for_its_own() {
    const TASK: &str = "task:one";
    for by_switch in [false, true] {
        let mut office = Office::behind(TASK, &[]);
        office.step(|state, _, changes| {
            let prompt = state.queue[0].clone();
            early_rows::write(state, 1, &prompt, changes).unwrap();
            if by_switch {
                state.carry(&[TASK.into()]).unwrap();
            }
        });

        office.step(|state, saved, changes| {
            cancel_waiting(state, saved, changes, 0, |id| id == TASK).unwrap();
        });

        // The same prompt, queued once more, gets its own row from a switch that carries it...
        office.change(|state, _| {
            let (text, at) = ("again".to_owned(), "now".to_owned());
            state
                .enqueue_identified(TASK.into(), text, PromptOrigin::Automatic, at)
                .unwrap();
        });
        let mut state = office.core.agent_state(PANE).unwrap();
        let mut changes = Changes::default();
        state.carry(&[TASK.into()]).unwrap();
        carried::record(&mut state, 1, &mut changes).unwrap();
        let written: Vec<_> = changes.messages.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(written, ["again"], "by a switch: {by_switch}");
        // ... and from its own start.
        assert_eq!(office.runs().as_deref(), Some("again"));
        office.turn_ends("end_turn");
        let mut said = office.seen().transcript;
        said.retain(|(role, _)| *role == TranscriptRole::User);
        let said: Vec<_> = said.iter().map(|(_, text)| text.as_str()).collect();
        assert_eq!(said, ["package", "again"], "by a switch: {by_switch}");
        office.end();
    }
}

#[test]
fn a_second_cancel_right_after_the_first_takes_nothing_more() {
    let mut office = Office::new(&["first", "second"]);
    assert_eq!(office.cancel()["cancelling"], true);
    let before = office.seen();
    let since = office.now();

    assert_eq!(office.cancel()["cancelling"], false);

    assert_eq!(office.seen(), before);
    assert_eq!(office.told(since), []);
    office.end();
}

/// The person has just begun to write.
fn writes(state: &mut State) {
    let now = crate::ports::Clock::now_ms(&crate::ports::SystemClock);
    state.report_draft(true, now);
}

#[test]
fn a_cancel_with_no_turn_and_nothing_about_to_start_changes_nothing() {
    type Case = (
        &'static str,
        &'static [&'static str],
        fn(&mut State, &mut StoredPane),
    );
    let cases: [Case; 6] = [
        ("nothing queued", &[], |_, _| ()),
        ("held by an earlier cancel", &["waits"], |state, _| {
            state.queue_paused = true;
        }),
        ("held by a draft", &["waits"], |state, _| {
            state.queue[0].origin = PromptOrigin::Automatic;
            writes(state);
        }),
        ("waits for sign-in", &["waits"], |state, _| {
            state.phase = Phase::NeedsLogin;
        }),
        ("the agent stopped", &["waits"], |state, saved| {
            state.phase = Phase::Faulted;
            saved.pane.state = PaneState::Dead;
        }),
        ("the engine's package", &["waits"], |state, _| {
            state.queue[0].prompt_id = PACKAGE.into();
        }),
    ];
    for (case, messages, prepare) in cases {
        let mut office = Office::new(messages);
        office.change(prepare);
        let before = office.seen();
        let since = office.now();

        let answer = office.cancel();

        assert_eq!(answer, json!({"paneId":PANE,"cancelling":false}), "{case}");
        assert_eq!(office.seen(), before, "{case}");
        assert_eq!(office.told(since), [], "{case}");
        office.end();
    }
}

const PACKAGE: &str = "continuation:one";
const MOVE: &str = "continuation:move:one";

#[test]
fn a_cancel_behind_the_package_holds_the_queue_and_takes_nothing_out() {
    type Case = (&'static str, fn(&mut State));
    let cases: [Case; 3] = [
        ("a person's message", |_| ()),
        ("automatic work", |state| {
            for prompt in &mut state.queue {
                prompt.origin = PromptOrigin::Automatic;
            }
        }),
        ("a message, while the person writes", |state| {
            writes(state);
        }),
    ];
    for (case, prepare) in cases {
        let mut office = Office::behind(PACKAGE, &["first"]);
        office.change(|state, _| prepare(state));
        let since = office.now();
        let before = office.seen();

        let answer = office.cancel();

        assert_eq!(answer, json!({"paneId":PANE,"cancelling":false}), "{case}");
        let held = Seen {
            paused: true,
            ..before
        };
        assert_eq!(held.waiting, ["package", "first"], "{case}");
        assert_eq!(office.seen(), held, "{case}");
        let paused = json!([null, "interrupted", null]);
        let told = [(event::PANE_QUEUE_PAUSED.to_owned(), paused)];
        assert_eq!(office.told(since), told, "{case}");
        // A second one has nothing more to say, and nothing runs meanwhile.
        office.cancel();
        assert_eq!(office.told(since), told, "{case}");
        assert_eq!(office.runs(), None, "{case}");
        assert_eq!(*office.sent.lock().unwrap(), "", "{case}");
        office.end();
    }
}

#[test]
fn a_queue_held_behind_the_package_survives_a_restart_and_resumes_with_the_package() {
    let mut office = Office::behind(PACKAGE, &["first"]);
    office.cancel();
    let held = office.seen();

    let mut office = office.restart();

    assert_eq!(office.seen(), held);
    assert!(held.paused);
    assert_eq!(office.runs(), None);
    office.ask(method::PANE_QUEUE_RESUME, json!({}));
    assert_eq!(office.runs().as_deref(), Some("package"));
    office.turn_ends("end_turn");
    assert_eq!(office.runs().as_deref(), Some("first"));
    office.end();
}

#[test]
fn a_cancel_while_the_pane_needs_sign_in_neither_loses_nor_starts_what_waits() {
    for mut office in [Office::new(&["first"]), Office::behind(PACKAGE, &["first"])] {
        office.change(|state, saved| {
            state.phase = Phase::NeedsLogin;
            saved.pane.state = PaneState::Starting;
            saved.pane.phrase = "Sign-in required".into();
        });
        let (before, since) = (office.seen(), office.now());

        let answer = office.cancel();

        assert_eq!(answer, json!({"paneId":PANE,"cancelling":false}));
        assert_eq!(office.seen(), before);
        assert_eq!(office.told(since), []);
        assert_eq!(office.runs(), None);
        // The person signs in, and what waited runs.
        office.change(|state, _| state.phase = Phase::Ready);
        assert_eq!(office.runs(), before.waiting.first().cloned());
        office.end();
    }
}

#[test]
fn a_queue_an_older_build_left_held_with_only_the_package_is_given_back_on_a_restart() {
    let mut office = Office::behind(PACKAGE, &[]);
    office.change(|state, _| state.queue_paused = true);

    let mut office = office.restart();

    assert!(!office.seen().paused);
    assert_eq!(office.runs().as_deref(), Some("package"));
    office.end();
}

#[test]
fn a_held_queue_with_only_the_package_left_is_given_back_and_the_package_runs() {
    let mut office = Office::behind(PACKAGE, &["first", "second"]);
    office.cancel();

    office.remove("first");
    assert!(office.seen().paused, "a message still waits");
    let since = office.now();
    office.remove("second");

    assert!(!office.seen().paused);
    let told = office.told(since);
    let resumed = told
        .iter()
        .filter(|(name, _)| name == event::PANE_QUEUE_RESUMED);
    assert_eq!(resumed.count(), 1);
    assert_eq!(office.runs().as_deref(), Some("package"));
    office.end();
}

#[test]
fn the_prompt_of_a_move_runs_while_the_message_behind_it_is_held() {
    let mut office = Office::behind(MOVE, &["first"]);

    assert_eq!(office.cancel()["cancelling"], false);

    assert!(office.seen().paused);
    assert_eq!(office.runs().as_deref(), Some("package"));
    office.turn_ends("end_turn");
    assert_eq!(office.runs(), None);
    assert_eq!(office.seen().waiting, ["first"]);
    office.end();
}

#[test]
fn a_running_turn_cancelled_ahead_of_only_a_package_holds_nothing() {
    let mut office = Office::new(&["runs"]);
    assert_eq!(office.runs().as_deref(), Some("runs"));
    office.change(|state, _| {
        let (text, at) = ("package".to_owned(), "now".to_owned());
        state
            .enqueue_identified(MOVE.into(), text, PromptOrigin::Automatic, at)
            .unwrap();
    });

    assert_eq!(office.cancel()["cancelling"], true);

    office.agent_confirms();
    assert!(!office.seen().paused);
    office.end();
}

#[test]
fn the_list_of_what_waits_leaves_the_package_out_on_every_page() {
    for package in [PACKAGE, MOVE] {
        let mut office = Office::behind(package, &["first", "second"]);
        let mut listed = Vec::new();
        let mut cursor = json!(null);
        loop {
            let mut params = json!({"limit":1});
            if cursor.is_string() {
                params["cursor"] = cursor;
            }
            let page = office.ask(method::PANE_QUEUE_LIST, params);
            for item in page["items"].as_array().unwrap() {
                listed.push(item["text"].as_str().unwrap().to_owned());
            }
            cursor = page["nextCursor"].clone();
            if cursor.is_null() {
                break;
            }
        }
        assert_eq!(listed, ["first", "second"], "{package}");
        office.end();
    }
}

#[test]
fn the_count_of_what_waits_leaves_the_package_out() {
    for package in [PACKAGE, MOVE] {
        let mut office = Office::behind(package, &["first", "second"]);
        let since = office.now();

        office.remove("second");

        let state = office.core.agent_state(PANE).unwrap();
        let first = state.queue.back().unwrap().prompt_id.clone();
        let (_, events) = office.core.store.replay(since).unwrap();
        let mut queued = events.iter().filter(|e| e.method == event::PANE_QUEUED);
        let told = &queued.next().unwrap().params;
        assert_eq!(told["n"], 1);
        assert_eq!(told["promptIds"], json!([first]));
        assert!(queued.next().is_none());
        office.end();
    }
}

#[test]
fn the_package_is_not_removed_by_its_id() {
    for id in [PACKAGE, "nobody-knows"] {
        let mut office = Office::behind(PACKAGE, &["first"]);
        let since = office.now();
        let before = office.seen();

        let answer = office.ask(method::PANE_QUEUE_REMOVE, json!({"promptId":id}));

        assert_eq!(answer, json!({"promptId":id,"removed":false}));
        assert_eq!(office.seen(), before);
        assert_eq!(office.told(since), []);
        office.end();
    }
}

#[test]
fn a_prompt_cancelled_while_the_agent_starts_leaves_the_pane_starting() {
    let mut office = Office::new(&["first"]);
    office.change(|state, saved| {
        state.phase = Phase::Opening;
        saved.pane.state = PaneState::Starting;
        saved.pane.phrase = "Opening a session".into();
    });

    assert_eq!(office.cancel()["cancelling"], true);

    let seen = office.seen();
    assert_eq!(seen.state, PaneState::Starting);
    assert_eq!(seen.phrase, "Opening a session");
    assert_eq!(seen.waiting, [""; 0]);
    assert!(!seen.finished_a_turn);
    let harness = office.core.agent_state(PANE).unwrap().launch.id;
    let known = office.core.store.harness_readiness(&harness).unwrap();
    assert!(
        known.is_none(),
        "a harness that never answered is not ready"
    );
    office.end();
}

/// What an earlier turn left open is answered as the end of a turn answers it: a write that began
/// cannot be taken back, and keeps its own answer.
#[test]
fn a_cancel_before_the_turn_answers_what_is_open_but_not_a_write_that_began() {
    let mut office = Office::new(&["first"]);
    let write = |sequence: u64| {
        let params = json!({"sessionId":"native","path":"/note","content":"text"});
        let (id, method) = (json!(sequence), "fs/write_text_file".to_owned());
        crate::agents::effects::receive(PANE, 1, sequence, id, method, params, 0)
    };
    let (mut began, waits) = (write(1), write(2));
    began.public["started"] = json!(true);
    let asked = [began.request_id.clone(), waits.request_id.clone()];
    let saved = office.core.pane(PANE).unwrap().stored.clone();
    let state = office.core.agent_state(PANE).unwrap();
    let changes = Changes {
        received: vec![began, waits],
        ..Changes::default()
    };
    office
        .core
        .commit_agent(saved, state, changes, None, json!({}))
        .unwrap();

    assert_eq!(office.cancel()["cancelling"], true);

    let answered = asked.map(|id| {
        let request = office.core.store.agent_request(&id).unwrap().unwrap();
        request.result.is_some()
    });
    assert_eq!(answered, [false, true]);
    office.end();
}
