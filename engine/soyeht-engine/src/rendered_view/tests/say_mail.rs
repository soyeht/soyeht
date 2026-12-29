//! What the tests of stored terminal messages share: a named receiver, an agent that sends to it,
//! and the background work driven to its end.

use super::prompt::show_screen;
use super::say_stand_in::{CLAUDE, with_line};
use super::*;
use crate::{errors::Result, offload::Background, test_panes::insert_terminal_pane};
use soyeht_protocol::{Actor, Role, TerminalHarness, method};
use soyeht_store::terminal_messages;

/// The agent `Plans`, which sends to the pane of the rig, `Reviews`.
pub(super) struct Mail {
    pub(super) sender: String,
    _outbox: outbox::Receiver,
}

impl Mail {
    pub(super) fn new(rig: &mut Rig) -> Self {
        let pane = &mut rig.core.panes.get_mut(&rig.pane).unwrap().stored.pane;
        pane.name = "Reviews".into();
        pane.terminal_harness = Some(TerminalHarness {
            id: CLAUDE.into(),
            name: "Claude".into(),
            version: None,
        });
        let workspace = pane.workspace_id.clone();
        let dir = rig.core.directory.clone();
        let plans = insert_terminal_pane(&mut rig.core, &dir, "Plans", false);
        let sending = &mut rig.core.panes.get_mut(&plans).unwrap().stored.pane;
        sending.workspace_id = workspace;
        let (tx, rx) = outbox::channel();
        let sender = rig.core.connect(true, false, tx).unwrap();
        let client = rig.core.clients.get_mut(&sender).unwrap();
        client.scope = format!("agent:{plans}");
        client.actor = Some(Actor {
            role: Role::Agent,
            client: "test".into(),
            device_id: None,
            pane_id: Some(plans),
        });
        rig.core.background = Background::default();
        Self {
            sender,
            _outbox: rx,
        }
    }

    pub(super) fn send(&self, rig: &mut Rig, text: &str, key: &str) -> Result<Value> {
        let params = json!({"targetPaneId": rig.pane, "text": text, "idempotencyKey": key});
        rig.core
            .agent_peer_method(&self.sender, method::AGENT_MESSAGE, &params)
    }
}

/// The id in the answer to a message that is typed at once.
pub(super) fn typed_now(answer: &Value) -> String {
    assert_eq!(answer["delivery"], "typing_now");
    assert!(answer.get("reason").is_none());
    answer["messageId"].as_str().unwrap().to_owned()
}

/// A message of `Plans` as the harness gets it.
pub(super) fn with_header(id: &str, text: &str) -> String {
    format!("[Plans → Reviews · {id}]\n{text}")
}

pub(super) fn stored(rig: &Rig, label: &str) -> terminal_messages::TerminalMessage {
    let id = label.strip_prefix("m:").unwrap_or(label);
    terminal_messages::received(&rig.core.store, &rig.pane, id)
        .unwrap()
        .unwrap()
}

/// Runs background steps until idle, letting the stand-in terminal `draw` each paste.
pub(super) fn drain(rig: &mut Rig, draw: impl Fn(&mut Rig)) {
    for _ in 0..500 {
        draw(rig);
        rig.core.apply_background();
        if !rig.core.background.has_work() {
            return;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("background work did not finish");
}

/// Draws the newest message in `typed` that was pasted since the last time, as the harness does.
pub(super) fn draw_newest(rig: &mut Rig, typed: &str, drawn: &AtomicUsize) {
    let pastes = typed.matches("\u{1b}[201~").count();
    if pastes == drawn.swap(pastes, Ordering::SeqCst) {
        return;
    }
    let message = typed.rsplit("\u{1b}[200~").next().unwrap();
    let message = message.split("\u{1b}[201~").next().unwrap();
    show_screen(rig, &with_line(message));
}
