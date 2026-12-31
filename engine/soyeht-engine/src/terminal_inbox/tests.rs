//! A terminal pane as the recipient of `agent.message`: who is found, what is refused and what is
//! stored.

use super::*;
use crate::{
    outbox,
    ports::{StorePort, testing::FixedClock},
    terminal_harness::TerminalHarnessSession,
    test_panes::{
        as_agent, core_with_workspace, handshaken_connection, insert_agent_pane,
        insert_terminal_pane,
    },
};
use serde_json::json;
use soyeht_protocol::{ErrorKind, TerminalHarness, method};
use soyeht_store::terminal_messages::{StateChange, TerminalMessageState};
use std::sync::Arc;

const WORKSPACE: &str = "workspace-1";

/// The agent `sender` and the terminal `Reviews`, which runs a harness, in one workspace.
struct Rig {
    core: Core,
    directory: std::path::PathBuf,
    sender: String,
    _outboxes: Vec<outbox::Receiver>,
}

impl Rig {
    fn new() -> Self {
        let (core, directory) = core_with_workspace(WORKSPACE);
        let mut rig = Self {
            core,
            directory,
            sender: String::new(),
            _outboxes: Vec::new(),
        };
        rig.sender = rig.agent("sender");
        rig.terminal("Reviews", true);
        rig
    }

    /// The agent pane `id`, and a connection that speaks for it.
    fn agent(&mut self, id: &str) -> String {
        insert_agent_pane(&mut self.core, &self.directory, id, WORKSPACE);
        let (sender, receiver) = outbox::channel();
        self._outboxes.push(receiver);
        as_agent(&mut self.core, id, sender)
    }

    /// The terminal pane `NAME-pane`, named `NAME`.
    fn terminal(&mut self, name: &str, harness: bool) -> String {
        let id = insert_terminal_pane(&mut self.core, &self.directory, name, false);
        let pane = &mut self.core.panes.get_mut(&id).unwrap().stored.pane;
        pane.workspace_id = WORKSPACE.into();
        pane.terminal_harness = harness.then(|| TerminalHarness {
            id: "registry.test".into(),
            name: "Test Harness".into(),
            version: None,
        });
        id
    }

    fn rename(&mut self, id: &str, name: &str) {
        let running = self.core.panes.get_mut(id).unwrap();
        running.stored.pane.name = name.into();
    }

    fn send(&mut self, from: &str, target: Value, text: &str) -> Result<AgentMessageResult> {
        let mut params = json!({"text":text,"idempotencyKey":uuid::Uuid::new_v4().to_string()});
        params
            .as_object_mut()
            .unwrap()
            .extend(target.as_object().unwrap().clone());
        self.core
            .agent_peer_method(from, method::AGENT_MESSAGE, &params)
            .map(|answer| serde_json::from_value(answer).unwrap())
    }

    fn message_reviews(&mut self, text: &str) -> Result<AgentMessageResult> {
        let sender = self.sender.clone();
        self.send(&sender, json!({"targetName":"reviews"}), text)
    }

    /// The kind and the words of the refusal of a message to `target`.
    fn refusal(&mut self, target: Value, text: &str) -> (ErrorKind, String) {
        let sender = self.sender.clone();
        let error = self.send(&sender, target, text).unwrap_err();
        (errors::kind(&error), error.to_string())
    }

    /// Moves the message `id` from one state to the next, as the engine does.
    fn moves(
        &mut self,
        id: &str,
        from: TerminalMessageState,
        to: TerminalMessageState,
        at_ms: i64,
    ) {
        let step = StateChange {
            from,
            to,
            at_ms,
            reason: None,
            input_key: None,
        };
        let key = format!("{id}-{at_ms}");
        StorePort::mutate(&mut self.core.store, "test", &key, "x", |tx| {
            assert!(terminal_messages::set_state_in(tx, id, &step)?);
            Ok((json!({}), Vec::new()))
        })
        .unwrap();
        on_state_changed(&mut self.core, id);
    }

    fn waiting(&self) -> usize {
        let open = terminal_messages::open_of(&self.core.store, "Reviews-pane", "sender", 0, "");
        open.unwrap().total
    }

    /// Takes the harness of `Reviews` for the one Soyeht started as the pane's process.
    fn started_by_soyeht(&mut self, generation: u32) {
        let session = TerminalHarnessSession::for_test("Reviews-key", generation, "session");
        let running = self.core.panes.get_mut("Reviews-pane").unwrap();
        let harness = running.stored.pane.terminal_harness.as_mut().unwrap();
        harness.id = session.harness.id().unwrap().to_owned();
        self.core
            .terminal_harnesses
            .insert("Reviews-pane".into(), session);
    }

    /// Sets up two panes named `Plans` (the second in `other_workspace`), sends a message from the
    /// second to `Reviews`, and returns a connection for `Reviews` and the message id.
    fn two_plans(&mut self, other_workspace: &str) -> (String, String) {
        let other = self.agent("other");
        self.rename("sender", "Plans");
        self.rename("other", "Plans");
        self.core
            .panes
            .get_mut("other")
            .unwrap()
            .stored
            .pane
            .workspace_id = other_workspace.into();
        let asked = self
            .send(&other, json!({"targetName":"Reviews"}), "which one?")
            .unwrap();
        let reviews = self.agent("reviews-binding");
        let actor = self.core.clients.get_mut(&reviews).unwrap().actor.as_mut();
        actor.unwrap().pane_id = Some("Reviews-pane".into());
        (reviews, asked.message_id.unwrap())
    }

    fn queued(&self, id: &str) -> usize {
        self.core.agents.get(id).unwrap().state.queue.len()
    }

    fn seed_queued(&mut self, id: &str, sender: &str, accepted_ms: i64) {
        let pane = &self.core.panes["sender"].stored.pane;
        let own = self.core.peer_source(pane).unwrap();
        let from = |pane_id: &str| AgentMessageSource {
            pane_id: pane_id.into(),
            ..own.clone()
        };
        let message = terminal_messages::NewTerminalMessage {
            id: id.into(),
            message_id: id.into(),
            recipient: from("Reviews-pane"),
            source: Some(from(sender)),
            idempotency_key: Some(id.into()),
            text: "waiting".into(),
            accepted_ms,
            delivery: AgentMessageDelivery::Held,
        };
        StorePort::mutate(&mut self.core.store, "test", id, "fill", |change| {
            terminal_messages::accept_in(change, &message, None)?;
            Ok((json!({}), Vec::new()))
        })
        .unwrap();
    }

    fn finish(self) {
        crate::test_paths::remove_after(self.core, self.directory);
    }
}

#[tokio::test]
async fn a_message_by_name_or_id_is_stored_reduced_with_its_sender_and_is_not_a_delivery() {
    let mut rig = Rig::new();
    let first = rig
        .message_reviews("look at\u{1b}[31m this\r\nplease")
        .unwrap();
    assert!(first.queued);
    // The person started this harness.
    assert_eq!(first.delivery, Some(AgentMessageDelivery::Held));
    assert_eq!(first.reason, Some(AgentMessageReason::ByHand));
    let sender = rig.sender.clone();
    let second = rig
        .send(&sender, json!({"targetPaneId":"Reviews-pane"}), "and this")
        .unwrap();
    assert_ne!(first.message_id, second.message_id);
    assert_eq!(rig.waiting(), 2);

    let stored = terminal_messages::queue_heads(&rig.core.store, "Reviews-pane")
        .unwrap()
        .remove(0);
    assert_eq!(stored.accepted.id, first.prompt_id);
    assert_eq!(
        first.message_id,
        Some(format!("m:{}", stored.accepted.message_id))
    );
    assert_eq!(stored.accepted.text, "look at[31m this\nplease");
    assert_eq!(stored.accepted.source.as_ref().unwrap().pane_id, "sender");
    assert_eq!(stored.state, TerminalMessageState::Queued);
    assert_eq!(stored.attempts, 0);
    rig.finish();
}

#[tokio::test]
async fn the_sender_is_told_why_a_message_is_held_or_what_it_waits_for() {
    let mut rig = Rig::new();
    let listed = |rig: &Rig| {
        let sender = rig.core.panes["sender"].stored.pane.clone();
        let item = rig.core.peer_listing(&sender).unwrap()["items"][0].clone();
        assert_eq!(item["canReceive"], true, "{item}");
        item["reason"].clone()
    };
    assert_eq!(listed(&rig), "by_hand");
    // The pane has another process than the one Soyeht started the harness as.
    rig.started_by_soyeht(2);
    assert_eq!(listed(&rig), "by_hand");
    rig.started_by_soyeht(1);
    assert_eq!(listed(&rig), Value::Null);
    let first = rig.message_reviews("hello").unwrap();
    assert_eq!(first.delivery, Some(AgentMessageDelivery::Waiting));
    assert_eq!(first.reason, Some(AgentMessageReason::Busy));
    let second = rig.message_reviews("and this").unwrap();
    assert_eq!(second.delivery, Some(AgentMessageDelivery::Waiting));
    assert_eq!(second.reason, Some(AgentMessageReason::Behind));
    // One Soyeht starts with no hook that tells its turns.
    assert!(!terminal_harness::tells_turns("registry.opencode"));
    rig.finish();
}

#[tokio::test]
async fn a_repeated_request_gives_the_first_answer_after_its_receipt_is_gone_and_stores_nothing() {
    let mut rig = Rig::new();
    let sender = rig.sender.clone();
    let send = |rig: &mut Rig, text: &str| {
        // The receipts are kept by connection scope: another one stands for a receipt that is gone.
        let client = rig.core.clients.get_mut(&sender).unwrap();
        client.scope = format!("agent:{}", uuid::Uuid::new_v4());
        rig.core.agent_peer_method(
            &sender,
            method::AGENT_MESSAGE,
            &json!({"targetName":"Reviews","text":text,"idempotencyKey":"once"}),
        )
    };
    let first = send(&mut rig, "hello").unwrap();
    assert_eq!(send(&mut rig, "hello").unwrap(), first);
    let conflict = send(&mut rig, "something else").unwrap_err();
    assert_eq!(errors::kind(&conflict), ErrorKind::IdempotencyConflict);
    assert_eq!(rig.waiting(), 1);
    let id = first["promptId"].as_str().unwrap();
    rig.moves(
        id,
        TerminalMessageState::Queued,
        TerminalMessageState::Typing,
        10,
    );
    assert_eq!(send(&mut rig, "hello").unwrap(), first);
    rig.finish();
}

#[tokio::test]
async fn a_reply_from_a_terminal_goes_to_the_pane_that_wrote_the_message() {
    let mut rig = Rig::new();
    let (reviews, id) = rig.two_plans(WORKSPACE);

    // The name alone is ambiguous, and an id nobody sent decides nothing.
    for hint in [json!({}), json!({"inReplyTo":"m:0"})] {
        let mut target = json!({"targetName":"plans"});
        let fields = target.as_object_mut().unwrap();
        fields.extend(hint.as_object().unwrap().clone());
        let error = rig.send(&reviews, target, "this one").unwrap_err();
        assert_eq!(errors::kind(&error), ErrorKind::InvalidParams);
    }
    rig.send(
        &reviews,
        json!({"targetName":"plans","inReplyTo":id}),
        "this one",
    )
    .unwrap();
    assert_eq!(rig.queued("other"), 1);
    assert_eq!(rig.queued("sender"), 0);
    rig.finish();
}

#[tokio::test]
async fn a_reply_that_names_only_the_message_goes_to_the_pane_that_wrote_it() {
    let mut rig = Rig::new();
    let (reviews, id) = rig.two_plans(WORKSPACE);
    rig.send(&reviews, json!({"inReplyTo":id}), "this one")
        .unwrap();
    assert_eq!((rig.queued("other"), rig.queued("sender")), (1, 0));

    let unknown = rig.send(&reviews, json!({"inReplyTo":"m:0"}), "who");
    assert_eq!(errors::kind(&unknown.unwrap_err()), ErrorKind::NotFound);
    let unnamed = rig.send(&reviews, json!({}), "nobody");
    assert_eq!(
        errors::kind(&unnamed.unwrap_err()),
        ErrorKind::InvalidParams
    );
    rig.core.panes.get_mut("other").unwrap().stored.closed = true;
    let closed = rig.send(&reviews, json!({"inReplyTo":id}), "gone");
    assert_eq!(errors::kind(&closed.unwrap_err()), ErrorKind::NotFound);
    assert_eq!(rig.queued("sender"), 0);
    rig.finish();
}

#[tokio::test]
async fn a_reply_never_goes_silently_to_another_pane_of_the_same_name() {
    let mut rig = Rig::new();
    let (reviews, id) = rig.two_plans("workspace-2");

    // Renamed original sender: the reply still reaches it, not the local pane of the old name.
    rig.rename("other", "Architect");
    rig.send(
        &reviews,
        json!({"targetName":"Plans","inReplyTo":id}),
        "still you",
    )
    .unwrap();
    assert_eq!(rig.queued("other"), 1);
    assert_eq!(rig.queued("sender"), 0);

    // Closed original sender: refused instead of falling back to the local pane of the same name.
    rig.core.panes.get_mut("other").unwrap().stored.closed = true;
    let closed = rig
        .send(
            &reviews,
            json!({"targetName":"Plans","inReplyTo":id}),
            "gone",
        )
        .unwrap_err();
    assert_eq!(errors::kind(&closed), ErrorKind::NotFound);
    assert_eq!(rig.queued("sender"), 0);

    // Unknown/gone message id with ambiguous name across workspaces: refused instead of picking own.
    rig.core.panes.get_mut("other").unwrap().stored.closed = false;
    rig.rename("other", "Plans");
    let stale = rig
        .send(
            &reviews,
            json!({"targetName":"Plans","inReplyTo":"m:0"}),
            "stale",
        )
        .unwrap_err();
    assert_eq!(errors::kind(&stale), ErrorKind::InvalidParams);
    assert_eq!(rig.queued("sender"), 0);

    // The name of a third pane is that pane, whoever sent the message.
    rig.rename("sender", "Livia");
    rig.send(
        &reviews,
        json!({"targetName":"Livia","inReplyTo":id}),
        "for you",
    )
    .unwrap();
    assert_eq!((rig.queued("sender"), rig.queued("other")), (1, 1));
    rig.finish();
}

/// What a terminal runs is read before a reply to it is taken, also by the name it had.
#[tokio::test]
async fn a_reply_to_a_terminal_that_was_renamed_is_still_for_a_terminal() {
    let mut rig = Rig::new();
    let (reviews, _) = rig.two_plans(WORKSPACE);
    let asked = rig.send(&reviews, json!({"targetPaneId":"sender"}), "done?");
    let id = asked.unwrap().message_id.unwrap();
    rig.rename("Reviews-pane", "Architect");
    // Its harness had left at the last read, and may be back.
    let asker = rig.core.panes.get_mut("Reviews-pane").unwrap();
    asker.stored.pane.terminal_harness = None;
    let sender = rig.core.panes["sender"].stored.pane.clone();
    for (hint, to_terminal) in [(json!(id), true), (json!("m:0"), false)] {
        let params = json!({"targetName":"Reviews","inReplyTo":hint,"text":"yes",
            "idempotencyKey":"k"});
        assert_eq!(rig.core.may_go_to_terminal(&sender, &params), to_terminal);
    }
    rig.finish();
}

#[tokio::test]
async fn a_name_a_terminal_and_an_agent_carry_is_an_error_that_tells_them_apart() {
    let mut rig = Rig::new();
    rig.agent("other");
    rig.rename("other", "REVIEWS");
    let (kind, words) = rig.refusal(json!({"targetName":"Reviews"}), "hello");
    assert_eq!(kind, ErrorKind::InvalidParams);
    assert!(words.contains("terminal pane Reviews-pane"), "{words}");
    assert!(words.contains(", pane other)"), "{words}");
    assert_eq!(rig.waiting(), 0);

    // Once the harness leaves, the terminal is no candidate: the name is the agent's.
    let running = rig.core.panes.get_mut("Reviews-pane").unwrap();
    running.stored.pane.terminal_harness = None;
    assert_eq!(rig.message_reviews("hello").unwrap().delivery, None);
    rig.finish();
}

#[tokio::test]
async fn a_malformed_request_is_told_what_it_always_was() {
    let mut rig = Rig::new();
    rig.agent("other");
    let sender = rig.sender.clone();
    let one = "Give exactly one of targetPaneId and targetName";
    for (params, words) in [
        (json!({"text":"hello"}), one),
        (json!({"targetName":7,"text":"hello"}), one),
        (
            json!({"targetPaneId":"other","targetName":"other","text":"hello"}),
            one,
        ),
        (json!({"targetPaneId":"other"}), "text must be a string"),
    ] {
        let answer = rig.core.agent_peer(&sender, method::AGENT_MESSAGE, &params);
        let error = answer.err().unwrap();
        assert_eq!(errors::kind(&error), ErrorKind::InvalidParams, "{params}");
        assert_eq!(error.to_string(), words, "{params}");
    }
    rig.finish();
}

#[tokio::test]
async fn a_shell_a_web_page_and_a_harness_that_takes_none_are_refused_with_the_reason() {
    let mut rig = Rig::new();
    rig.terminal("Scratch", false);
    let other = rig.terminal("Other", true);
    let running = rig.core.panes.get_mut(&other).unwrap();
    let harness = running.stored.pane.terminal_harness.as_mut().unwrap();
    harness.id = terminal_harness::GEMINI_HARNESS_ID.into();
    rig.agent("page");
    rig.rename("page", "Dashboard");
    rig.core.panes.get_mut("page").unwrap().stored.pane.mode = PaneMode::Web;
    for (target, reason) in [
        (json!({"targetName":"scratch"}), NO_HARNESS_REASON),
        (json!({"targetPaneId":"Scratch-pane"}), NO_HARNESS_REASON),
        (json!({"targetName":"other"}), NO_RECIPIENT_REASON),
        (json!({"targetPaneId":other}), NO_RECIPIENT_REASON),
        (json!({"targetName":"dashboard"}), "no recorded creator"),
        (json!({"targetPaneId":"page"}), "no recorded creator"),
    ] {
        let (kind, words) = rig.refusal(target.clone(), "hello");
        assert_eq!(kind, ErrorKind::NotFound, "{target}");
        assert!(words.contains(reason), "{target}: {words}");
    }
    // It is still a harness the list names, as one that takes no message.
    let sender = rig.core.panes["sender"].stored.pane.clone();
    let listed = rig.core.peer_listing(&sender).unwrap();
    let mut items = listed["items"].as_array().unwrap().iter();
    let item = items.find(|item| item["paneId"] == *other).unwrap();
    assert_eq!(item["canReceive"], false);
    assert!(item.get("reason").is_none(), "{item}");
    rig.finish();
}

#[tokio::test]
async fn the_longest_message_fits_one_terminal_input_and_a_longer_one_is_refused_with_the_limit() {
    let mut rig = Rig::new();
    rig.started_by_soyeht(1);
    let (kind, words) = rig.refusal(
        json!({"targetName":"Reviews"}),
        &"é".repeat(TEXT_BYTES / 2 + 1),
    );
    assert_eq!(kind, ErrorKind::InvalidParams);
    assert!(words.contains(&TEXT_BYTES.to_string()), "{words}");
    // What was refused counts for nothing.
    assert_eq!(rig.waiting(), 0);
    rig.message_reviews(&"x".repeat(TEXT_BYTES)).unwrap();

    // What the engine types around the words fits with them: the header of the
    // longest names on a second try, the line that says how to reply, the marks of a paste and
    // the Enter.
    let name = "\u{1f980}".repeat(limits::AGENT_NAME_CHARS);
    let header = peer::header(&name, &name, "F8C1A");
    let around = format!(
        "{header} · repeat\n(reply: soyeht message {name} \"...\")\n\u{1b}[200~\u{1b}[201~\r"
    );
    assert!(around.len() <= RESERVED_BYTES, "{}", around.len());
    rig.finish();
}

#[tokio::test]
async fn the_seventh_message_of_a_sender_waits_and_another_sender_has_its_own_rate() {
    let mut rig = Rig::new();
    let other = rig.agent("other");
    for _ in 0..limits::AGENT_MESSAGES_PER_WINDOW {
        rig.message_reviews("hello").unwrap();
    }
    let (kind, _) = rig.refusal(json!({"targetName":"Reviews"}), "hello");
    assert_eq!(kind, ErrorKind::RateLimited);
    rig.send(&other, json!({"targetName":"Reviews"}), "hello")
        .unwrap();
    assert_eq!(rig.waiting(), limits::AGENT_MESSAGES_PER_WINDOW + 1);
    rig.finish();
}

#[tokio::test]
async fn the_message_past_a_bound_is_refused_with_the_count_and_an_expired_one_makes_room() {
    let mut rig = Rig::new();
    let now_ms = rig.core.now_ms();
    let refused = |rig: &mut Rig, words: &str| {
        let (kind, told) = rig.refusal(json!({"targetName":"Reviews"}), "one more");
        assert_eq!(kind, ErrorKind::PaneBusy);
        assert!(told.starts_with(words), "{told}");
    };
    // One that waited its whole time does not count, whether or not it was marked.
    rig.seed_queued("too-old", "sender", now_ms - TTL_MS);
    for at in 1..limits::TERMINAL_MESSAGES_PER_SENDER {
        rig.seed_queued(&format!("own-{at}"), "sender", now_ms);
    }
    rig.message_reviews("the last one of this sender").unwrap();
    let oldest = terminal_messages::queue_heads(&rig.core.store, "Reviews-pane").unwrap();
    assert_eq!(oldest[0].accepted.id, "own-1");
    refused(&mut rig, "10 of your messages already wait");

    for at in limits::TERMINAL_MESSAGES_PER_SENDER..limits::TERMINAL_MESSAGES_PENDING {
        let sender = format!("other-{}", at / limits::TERMINAL_MESSAGES_PER_SENDER);
        rig.seed_queued(&format!("other-{at}"), &sender, now_ms);
    }
    assert_eq!(rig.waiting(), limits::TERMINAL_MESSAGES_PENDING);
    refused(&mut rig, "50 messages already wait");
    rig.finish();
}

#[tokio::test]
async fn engine_notes_to_a_terminal_pane_are_bounded_and_keep_peer_messages_visible() {
    let mut rig = Rig::new();
    let builder = rig.terminal("Builder", true);
    let builder_conn = {
        let (tx, rx) = outbox::channel();
        rig._outboxes.push(rx);
        as_agent(&mut rig.core, &builder, tx)
    };
    let (human, rx) = handshaken_connection(&mut rig.core);
    rig._outboxes.push(rx);

    let mut now = 1_000_000_i64;
    // Each message the person dismisses leaves the sender a note.
    let mut leave_notes = |rig: &mut Rig, count: usize| {
        for at in 0..count {
            if at % limits::AGENT_MESSAGES_PER_WINDOW == 0 {
                now += limits::AGENT_MESSAGE_WINDOW_SEC as i64 * 1_000 + 1_000;
                rig.core.clock = Arc::new(FixedClock(now));
            }
            let sent = rig
                .send(&builder_conn, json!({"targetName":"Reviews"}), "ping")
                .unwrap();
            let id = sent.message_id.unwrap();
            let params = json!({
                "paneId": "Reviews-pane", "messageId": id, "idempotencyKey": format!("d-{id}"),
            });
            let dismiss = (human.as_str(), method::PANE_MESSAGE_DISMISS, &params);
            request(&mut rig.core, dismiss).unwrap();
        }
    };
    leave_notes(&mut rig, limits::TERMINAL_MESSAGES_PENDING + 5);

    let sender = rig.sender.clone();
    let peer = rig
        .send(&sender, json!({"targetPaneId": builder}), "real message")
        .unwrap();
    let open_notes = terminal_messages::non_final(&rig.core.store)
        .unwrap()
        .into_iter()
        .filter(|m| m.accepted.recipient.pane_id == builder && m.accepted.source.is_none())
        .count();
    assert!(
        open_notes <= limits::TERMINAL_MESSAGES_PER_SENDER,
        "expected bounded notes, got {open_notes}"
    );

    let mut panes = vec![json!({"paneId": builder})];
    snapshot_panes(&rig.core, &mut panes).unwrap();
    let items = panes[0]["terminalMessages"].as_array().unwrap();
    let peer_id = peer.message_id.as_deref().unwrap();
    assert!(
        items.iter().any(|item| item["messageId"] == peer_id),
        "peer message {peer_id} pushed out of strip"
    );

    // A `needs_you` note is never dropped to make room for newer notes.
    let kept = terminal_messages::queue_heads(&rig.core.store, &builder)
        .unwrap()
        .into_iter()
        .find(|m| m.accepted.source.is_none())
        .unwrap();
    let kept_id = kept.accepted.id.clone();
    let (queued, needs_you) = (TerminalMessageState::Queued, TerminalMessageState::NeedsYou);
    rig.moves(&kept_id, queued, needs_you, 1_000_000);
    leave_notes(&mut rig, limits::TERMINAL_MESSAGES_PER_SENDER + 2);
    let still = terminal_messages::by_id(&rig.core.store, &kept_id)
        .unwrap()
        .unwrap();
    assert_eq!(still.state, TerminalMessageState::NeedsYou);
    rig.finish();
}

#[tokio::test]
async fn soyeht_started_harness_without_turn_hooks_reports_h5_reason() {
    let mut rig = Rig::new();
    let mut session = TerminalHarnessSession::for_test("Reviews-key", 1, "session");
    let old_id = session.harness.id().unwrap().to_owned();
    let raw = serde_json::to_string(&session.harness)
        .unwrap()
        .replace(&old_id, "registry.opencode");
    session.harness = serde_json::from_str(&raw).unwrap();
    let id = session.harness.id().unwrap().to_owned();
    assert_eq!(id, "registry.opencode");
    assert!(!terminal_harness::tells_turns(&id));
    let running = rig.core.panes.get_mut("Reviews-pane").unwrap();
    running.stored.pane.terminal_harness.as_mut().unwrap().id = id;
    rig.core
        .terminal_harnesses
        .insert("Reviews-pane".into(), session);

    let pane = &rig.core.panes["Reviews-pane"].stored.pane;
    assert_eq!(held(&rig.core, pane), Some(AgentMessageReason::ByHand));
    rig.finish();
}

#[tokio::test]
async fn queued_message_reverted_from_typing_after_escalate_deadline_still_escalates_once() {
    let mut rig = Rig::new();
    let sent = rig.message_reviews("stuck").unwrap();
    let id = sent.prompt_id;
    let escalate_ms = limits::TERMINAL_ESCALATE_SEC as i64 * 1_000;
    let (queued, typing) = (TerminalMessageState::Queued, TerminalMessageState::Typing);
    // The typing starts just before the note is due and gives up just after it; the second time
    // the sender was told already.
    for (began, gave_up) in [(-500, 500), (5_000, 6_000)] {
        for (from, to, late) in [(queued, typing, began), (typing, queued, gave_up)] {
            let at_ms = 1_000_000 + escalate_ms + late;
            rig.core.clock = Arc::new(FixedClock(at_ms));
            rig.moves(&id, from, to, at_ms);
        }
        advance(&mut rig.core).unwrap();
        assert_eq!(rig.queued("sender"), 1);
    }
    rig.finish();
}

#[tokio::test]
async fn in_flight_message_does_not_wake_expiry_until_it_can_expire_again() {
    let mut rig = Rig::new();
    let now = 1_000_000_i64;
    rig.core.clock = Arc::new(FixedClock(now));
    let sent = rig.message_reviews("stuck").unwrap();
    let id = sent.prompt_id;
    rig.moves(
        &id,
        TerminalMessageState::Queued,
        TerminalMessageState::Typing,
        now + 1,
    );

    let past = now + TTL_MS + 10_000;
    rig.core.clock = Arc::new(FixedClock(past));
    advance(&mut rig.core).unwrap();
    let mut next = crate::tick_due::Next::default();
    dues(&rig.core, &mut next, past);
    assert_eq!(next.soonest(), None);

    rig.moves(
        &id,
        TerminalMessageState::Typing,
        TerminalMessageState::Queued,
        past + 1,
    );
    let mut next = crate::tick_due::Next::default();
    dues(&rig.core, &mut next, past + 1);
    assert_eq!(next.soonest(), Some(std::time::Duration::ZERO));
    advance(&mut rig.core).unwrap();
    assert_eq!(
        terminal_messages::by_id(&rig.core.store, &id)
            .unwrap()
            .unwrap()
            .state,
        TerminalMessageState::Expired
    );
    rig.finish();
}

fn reason_of(rx: &mut outbox::Receiver, mid: &str) -> Option<Value> {
    crate::test_panes::notifications(rx)
        .into_iter()
        .filter(|(n, p)| n == "pane.message" && p["message"]["messageId"] == mid)
        .map(|(_, p)| p["message"]["reason"].clone())
        .next_back()
}

#[test]
fn needs_you_and_pasted_emit_reason_changed_for_next_queued_message() {
    let mut rig = Rig::new();
    rig.started_by_soyeht(1);
    let (human, mut rx) = handshaken_connection(&mut rig.core);
    rig.core.clients.get_mut(&human).unwrap().events = true;

    let m1 = rig.message_reviews("first").unwrap();
    let m2 = rig.message_reviews("second").unwrap();
    let m3 = rig.message_reviews("third").unwrap();
    assert_eq!(m2.reason, Some(AgentMessageReason::Behind));

    let (queued, typing) = (TerminalMessageState::Queued, TerminalMessageState::Typing);
    for (from_id, to, next_mid) in [
        (
            &m1.prompt_id,
            TerminalMessageState::NeedsYou,
            &m2.message_id,
        ),
        (&m2.prompt_id, TerminalMessageState::Pasted, &m3.message_id),
    ] {
        crate::test_panes::notifications(&mut rx);
        rig.moves(from_id, queued, typing, 10);
        rig.moves(from_id, typing, to, 11);
        let mid = next_mid.as_deref().unwrap();
        assert_eq!(reason_of(&mut rx, mid), Some(json!("busy")));
    }
    rig.finish();
}

#[tokio::test]
async fn aged_in_flight_message_still_counts_as_ahead_of_new_message() {
    let mut rig = Rig::new();
    rig.started_by_soyeht(1);
    let now = 1_000_000_i64;
    rig.core.clock = Arc::new(FixedClock(now));
    let m1 = rig.message_reviews("first").unwrap();
    rig.moves(
        &m1.prompt_id,
        TerminalMessageState::Queued,
        TerminalMessageState::Typing,
        now + 1,
    );

    rig.core.clock = Arc::new(FixedClock(now + TTL_MS + 10_000));
    let m2 = rig.message_reviews("second").unwrap();
    assert_eq!(m2.reason, Some(AgentMessageReason::Behind));
    rig.finish();
}

#[test]
fn a_full_snapshot_leaves_out_the_newest_that_wait_and_never_a_pasted_one() {
    let mut rig = Rig::new();
    let pasted = rig.message_reviews("first").unwrap();
    rig.moves(
        &pasted.prompt_id,
        TerminalMessageState::Queued,
        TerminalMessageState::Pasted,
        10,
    );
    let now_ms = rig.core.now_ms();
    for at in 0..limits::TERMINAL_MESSAGES_PENDING {
        rig.seed_queued(&format!("fill-{at}"), &format!("s-{at}"), now_ms);
    }
    let mut panes = vec![json!({"paneId": "Reviews-pane"})];
    snapshot_panes(&rig.core, &mut panes).unwrap();
    let items = panes[0]["terminalMessages"].as_array().unwrap();
    let pasted_id = pasted.message_id.as_deref().unwrap();
    assert_eq!(items.len(), limits::TERMINAL_MESSAGES_PENDING);
    assert_eq!(items.last().unwrap()["messageId"], pasted_id);
    assert_eq!(items[0]["promptId"], "fill-0");
    rig.finish();
}

#[test]
fn reverting_typing_to_queued_emits_reason_changed_for_other_harness() {
    let mut rig = Rig::new();
    let (human, mut rx) = handshaken_connection(&mut rig.core);
    rig.core.clients.get_mut(&human).unwrap().events = true;
    let m1 = rig.message_reviews("for first").unwrap();
    let (queued, typing) = (TerminalMessageState::Queued, TerminalMessageState::Typing);
    rig.moves(&m1.prompt_id, queued, typing, 10);

    rig.started_by_soyeht(1);
    let harness = rig.core.panes.get_mut("Reviews-pane").unwrap();
    harness.stored.pane.terminal_harness.as_mut().unwrap().name = "Second Harness".into();
    let m2 = rig.message_reviews("for second").unwrap();
    assert_eq!(m2.reason, Some(AgentMessageReason::Behind));
    crate::test_panes::notifications(&mut rx);

    rig.moves(&m1.prompt_id, typing, queued, 11);
    let mid = m2.message_id.as_deref().unwrap();
    assert_eq!(reason_of(&mut rx, mid), Some(json!("busy")));
    rig.finish();
}
