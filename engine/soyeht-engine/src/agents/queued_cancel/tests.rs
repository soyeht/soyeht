use super::*;
use crate::{
    agents::{continuation, early_rows, responses},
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
    fn new(messages: &[&str]) -> Self {
        let (mut core, folder) = test_panes::core_with_agent(&[]);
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
        let mut office = Self {
            core,
            folder,
            connection,
            sent,
        };
        office.change(|state, _| state.session_id = Some("native".into()));
        for text in messages {
            let params = json!({"paneId":PANE,"text":text,"idempotencyKey":text});
            crate::agents::prompt(&mut office.core, &office.connection, &params, Vec::new())
                .unwrap();
        }
        office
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

    fn cancel(&mut self) -> Value {
        let key = uuid::Uuid::new_v4().to_string();
        let params = json!({"paneId":PANE,"idempotencyKey":key});
        self.core
            .agent_method(&self.connection, method::PANE_CANCEL, &params)
            .unwrap()
    }

    /// The agent answers the turn it was told to cancel.
    fn agent_confirms(&mut self) {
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
            Ok(json!({"stopReason":"cancelled"})),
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
            state.draft_until_ms = i64::MAX;
        }),
        ("waits for sign-in", &["waits"], |state, _| {
            state.phase = Phase::NeedsLogin;
        }),
        ("the agent stopped", &["waits"], |state, saved| {
            state.phase = Phase::Faulted;
            saved.pane.state = PaneState::Dead;
        }),
        ("the engine's package", &["waits"], |state, _| {
            state.queue[0].prompt_id = format!("{}one", continuation::PROMPT_PREFIX);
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
