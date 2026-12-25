//! The object the Kotlin app holds: it pairs, connects as a device, keeps the replica the desktop
//! client keeps, and answers the views' questions from it.

use crate::{
    CoreError,
    composer::{self, ComposerControls, HarnessChoices},
    conversation::{self, Conversation},
    overview::{self, Overview},
    terminal::{self, KeyPress, TerminalFrame},
    usage::{self, UsageGauge},
};
use soyeht_client::{
    Command, Effect, Engine, Error, Event, PackageFolder, State,
    device::{self, Cancel, Credential, PairingFailure},
    keys,
    state::Connection,
};
use soyeht_protocol::{
    client_policy::{CLIENT_NAME_ANDROID, CLIENT_NAME_ANDROID_DEV},
    limits, pairing_link,
};
use std::{
    collections::HashSet,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
};

/// The client name in `hello`: `android-dev` in a debug build, so the engine's log tells a person's
/// phone from a developer's.
const CLIENT: &str = if cfg!(debug_assertions) {
    CLIENT_NAME_ANDROID_DEV
} else {
    CLIENT_NAME_ANDROID
};

/// What the views are told as it happens.
#[uniffi::export(with_foreign)]
pub trait Listener: Send + Sync {
    /// The replica changed: ask for what is on screen again.
    fn changed(&self);
}

/// What one pairing tells as it goes. Each has its own, so that what a cancelled one still says is
/// never taken for the code of the next.
#[uniffi::export(with_foreign)]
pub trait PairingListener: Send + Sync {
    /// The code of this device's key, to compare with the one the computer shows (the short
    /// comparison code, ADR 0152; the whole fingerprint when it has none).
    fn fingerprint(&self, fingerprint: String);
    /// The computer has the proof and waits for the person to allow access.
    fn waiting_for_approval(&self);
}

/// The name this phone gives itself when it pairs, which the person reads on the computer: its maker
/// and model, cut to the longest name the engine takes (`limits::DEVICE_NAME_BYTES`) at a character.
#[uniffi::export]
pub fn device_name(maker: String, model: String) -> String {
    let mut name = format!("{maker} {model}").trim().to_owned();
    while name.len() > limits::DEVICE_NAME_BYTES {
        name.pop();
    }
    name
}

/// A message the engine did not take, to put back in the composer of its pane.
#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct ReturnedPrompt {
    pub pane_id: String,
    pub text: String,
}

/// What a pane's message field holds once `returned` comes back and `newer` was typed since.
#[uniffi::export]
pub fn returned_text(returned: String, newer: String) -> String {
    soyeht_client::composer::returned_text(&returned, &newer)
}

#[derive(Default)]
struct Replica {
    state: State,
    /// The computer refused this device's access: the person has to pair again.
    refused: Option<String>,
    /// Messages the engine did not take, kept outside `state` so a disconnect does not lose them.
    returned: Vec<ReturnedPrompt>,
    /// The questions whose answer is on its way.
    answered: HashSet<String>,
}

impl Replica {
    fn keep_returned(&mut self, pane_id: String, text: String) {
        match self
            .returned
            .iter_mut()
            .find(|held| held.pane_id == pane_id)
        {
            Some(held) => held.text = soyeht_client::composer::returned_text(&held.text, &text),
            None => self.returned.push(ReturnedPrompt { pane_id, text }),
        }
    }

    /// Applies what the engine's connection said, and returns what the client does next.
    fn take(&mut self, event: Event) -> Vec<Effect> {
        // When the connection ended and emptied `state`, a prompt failing because of that still
        // comes back even though its pane is no longer in `state`.
        let event = match event {
            Event::PromptReturned(returned) if self.state.connection != Connection::Connected => {
                self.keep_returned(returned.pane_id, returned.typed);
                return Vec::new();
            }
            other => other,
        };
        // The answer that failed is not named, so every question can be answered again: a second
        // answer to one the engine took is only refused.
        if matches!(event, Event::Problem { .. } | Event::Disconnected(_)) {
            self.answered.clear();
        }
        let refusal = match &event {
            Event::Problem { cause, message } if Credential::refused_cause(cause) => {
                Some(overview::refusal_text(cause, message))
            }
            _ => None,
        };
        // A server that is gone, or that refused this device, leaves nothing to show.
        if refusal.is_some() || matches!(event, Event::Disconnected(_)) {
            self.state = State::default();
        }
        if refusal.is_some() {
            self.refused = refusal;
        }
        let effects = self.state.apply(event);
        for returned in self.state.take_returned_prompts() {
            self.keep_returned(returned.pane_id, returned.typed);
        }
        self.state.draw_one_overdue_history();
        // A device that is accepted again is no longer refused: a later lost line is only that.
        if self.state.connection == Connection::Connected {
            self.refused = None;
        }
        effects
    }
}

#[derive(uniffi::Object)]
pub struct Core {
    listener: Arc<dyn Listener>,
    replica: Arc<Mutex<Replica>>,
    engine: Mutex<Option<Arc<Engine>>>,
    /// Ends the pairing that is waiting, if there is one.
    pairing: Mutex<Arc<Cancel>>,
    /// Which provider's meter reads each harness; the contract's rule unless the app chose otherwise.
    /// Which connection the replica belongs to: the events of an earlier one are dropped, not applied.
    epoch: Arc<AtomicU64>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[uniffi::export]
impl Core {
    #[uniffi::constructor]
    pub fn new(listener: Arc<dyn Listener>) -> Arc<Self> {
        Arc::new(Self {
            listener,
            replica: Arc::default(),
            engine: Mutex::default(),
            pairing: Mutex::default(),
            epoch: Arc::default(),
        })
    }

    /// Pairs with the computer a pairing link names, calling this device `device_name`. Blocks until
    /// the person allows access there; returns the access to keep, which `connect` takes back.
    pub fn pair(
        &self,
        link: String,
        device_name: String,
        listener: Arc<dyn PairingListener>,
    ) -> Result<String, CoreError> {
        let cancel = Arc::new(Cancel::default());
        *lock(&self.pairing) = Arc::clone(&cancel);
        let credential = device::pair(
            &link,
            &device_name,
            // Whether this device is a phone or a tablet is the Android app's to say, when it asks.
            None,
            &mut |progress| match progress {
                device::Progress::Fingerprint(fingerprint) => {
                    // The short code the Mac shows too (ADR 0152); the whole fingerprint when it
                    // has none.
                    let code = pairing_link::comparison_code(&fingerprint);
                    listener.fingerprint(code.unwrap_or(fingerprint));
                }
                device::Progress::WaitingForApproval => listener.waiting_for_approval(),
            },
            &cancel,
        )?;
        Ok(credential.to_json()?)
    }

    /// Gives up a pairing that is waiting for the person: it ends at once, and never returns access.
    pub fn cancel_pairing(&self) {
        lock(&self.pairing).stop();
    }

    /// Connects with saved access and keeps connecting until `disconnect`.
    pub fn connect(&self, credential: String) -> Result<(), CoreError> {
        let credential = Credential::from_json(&credential).map_err(|error| match error {
            Error::Json(_) => CoreError::PairAgain {
                reason: PairingFailure::PairAgain.to_string(),
            },
            other => other.into(),
        })?;
        self.disconnect();
        let mine = self.epoch.fetch_add(1, Ordering::AcqRel) + 1;
        *lock(&self.replica) = Replica::default();
        let (engine, inbox) =
            Engine::start_device(credential, CLIENT, None, PackageFolder::Profile);
        let engine = Arc::new(engine);
        // The thread below holds the engine weakly: the engine's workers hold the other end of its
        // queue, so a strong hold would keep both alive for ever.
        let weak = Arc::downgrade(&engine);
        *lock(&self.engine) = Some(engine);
        let (replica, listener) = (Arc::clone(&self.replica), Arc::clone(&self.listener));
        let epoch = Arc::clone(&self.epoch);
        std::thread::spawn(move || {
            while let Ok(event) = inbox.recv_blocking() {
                let effects = {
                    let mut replica = lock(&replica);
                    if epoch.load(Ordering::Acquire) != mine {
                        break;
                    }
                    replica.take(event)
                };
                let Some(engine) = weak.upgrade() else {
                    break;
                };
                for effect in effects {
                    for command in effect.commands() {
                        let sent = {
                            let mut replica = lock(&replica);
                            // A newer connection has a replica of its own, which waits for
                            // nothing this one asks.
                            if epoch.load(Ordering::Acquire) != mine {
                                break;
                            }
                            engine.send_for(&mut replica.state, command)
                        };
                        // A command the queue refuses is a connection that stopped answering; the
                        // engine reconnects and the replica starts again from a snapshot.
                        if sent.is_err() {
                            engine.resync();
                        }
                    }
                    if matches!(effect, Effect::Resync) {
                        engine.resync();
                    }
                }
                listener.changed();
            }
        });
        Ok(())
    }

    /// Ends the connection and forgets what it held.
    pub fn disconnect(&self) {
        // The epoch moves on, so what the old connection still says is not applied.
        self.epoch.fetch_add(1, Ordering::AcqRel);
        if let Some(engine) = lock(&self.engine).take() {
            engine.stop();
        }
        *lock(&self.replica) = Replica::default();
    }

    pub fn overview(&self) -> Overview {
        let replica = lock(&self.replica);
        overview::overview(&replica.state, replica.refused.as_deref())
    }

    /// The screen of a terminal pane, at the size the pane has on the computer. The phone never
    /// asks the computer to resize it (ADR 0013).
    pub fn terminal(&self, pane_id: String) -> Option<TerminalFrame> {
        lock(&self.replica)
            .state
            .shown_screen(&pane_id)
            .map(terminal::frame)
    }

    /// Text the person typed into a terminal pane.
    pub fn type_text(&self, pane_id: String, text: String) {
        self.send(Command::Input {
            pane_id,
            bytes: text.into_bytes(),
        });
    }

    /// A key that is not text: Enter, an arrow, Escape, a Control combination.
    pub fn press_key(&self, pane_id: String, press: KeyPress) {
        let bytes = lock(&self.replica)
            .state
            .screen(&pane_id)
            .and_then(|screen| terminal::encode(&press, screen));
        if let Some(bytes) = bytes {
            self.send(Command::Input { pane_id, bytes });
        }
    }

    /// Pasted text, wrapped for programs that asked for bracketed paste.
    pub fn paste(&self, pane_id: String, text: String) {
        let bracketed = lock(&self.replica)
            .state
            .screen(&pane_id)
            .is_some_and(|screen| screen.bracketed_paste());
        self.send(Command::Input {
            pane_id,
            bytes: keys::paste(&text, bracketed),
        });
    }

    pub fn conversation(&self, pane_id: String) -> Option<Conversation> {
        let replica = lock(&self.replica);
        conversation::conversation(&replica.state, &replica.answered, &pane_id)
    }

    /// Asks the engine for the usage of every provider. The answer reaches `usage_gauge` through the replica.
    pub fn load_usage(&self) {
        self.send(Command::LoadUsage);
    }

    /// The usage ring of an agent pane: the meter of the provider that reads its harness.
    pub fn usage_gauge(&self, pane_id: String) -> Option<UsageGauge> {
        usage::gauge(&lock(&self.replica).state, &pane_id)
    }

    /// The usage ring of every provider the engine meters: the rings of the app rail.
    pub fn usage_gauges(&self) -> Vec<UsageGauge> {
        usage::gauges(&lock(&self.replica).state)
    }

    /// The controls under the message field of an agent pane: the harness chip, and the model, effort
    /// and permission menus the session offers.
    pub fn composer(&self, pane_id: String) -> Option<ComposerControls> {
        composer::composer(&lock(&self.replica).state, &pane_id)
    }

    /// The harnesses an agent pane can be switched to, laid out as the new-agent picker lays them out.
    pub fn harness_choices(&self, pane_id: String) -> Option<HarnessChoices> {
        composer::harness_choices(&lock(&self.replica).state, &pane_id)
    }

    /// Asks the engine for the harnesses it can start; `rescan` reads the machine's environment again
    /// first. The answer reaches `harness_choices` through the replica.
    pub fn load_harnesses(&self, rescan: bool) {
        self.send(Command::LoadHarnesses { rescan });
    }

    /// Chooses a value of one of the session's menus (model, effort, permission mode).
    pub fn choose_option(&self, pane_id: String, config_id: String, value: String) {
        self.send(Command::SetConfig {
            pane_id,
            config_id,
            value,
        });
    }

    /// Restarts the pane on another harness and hands the conversation over, when it may be: a switch
    /// that is not allowed now (disconnected, a change in flight, one running, a harness that cannot
    /// start) is not sent.
    pub fn switch_harness(&self, pane_id: String, harness: String) {
        let command = composer::switch_command(&lock(&self.replica).state, &pane_id, &harness);
        if let Some(command) = command {
            self.send(command);
        }
    }

    pub fn send_prompt(&self, pane_id: String, text: String) -> bool {
        if text.trim().is_empty() {
            return false;
        }
        self.send(Command::Prompt {
            pane_id,
            typed: Some(text.clone()),
            text,
            attachments: Vec::new(),
        })
    }

    /// Messages the engine did not take, once, for the views to put back in their composers.
    pub fn take_returned_prompts(&self) -> Vec<ReturnedPrompt> {
        std::mem::take(&mut lock(&self.replica).returned)
    }

    /// Answers a question once: what is tapped while an answer is on its way sends nothing.
    pub fn answer_permission(&self, pane_id: String, request_id: String, option_id: String) {
        let engine = lock(&self.engine);
        // Held until the answer is sent: its failure, or an earlier one, is applied before or after.
        let mut replica = lock(&self.replica);
        if replica.answered.contains(&request_id) {
            return;
        }
        let answer = Command::AnswerPermission {
            pane_id,
            request_id: request_id.clone(),
            option_id,
        };
        if hand_over(engine.as_deref(), &mut replica.state, answer) {
            replica.answered.insert(request_id);
        }
    }

    /// The pane the person looks at takes the keyboard on the computer too.
    pub fn focus(&self, pane_id: String) {
        let refill = {
            let mut replica = lock(&self.replica);
            replica.state.focus_pane(&pane_id);
            replica.state.refill_transcript(&pane_id)
        };
        if let Some(command) = refill {
            self.send(command);
        }
        self.send(Command::Focus { pane_id });
    }
}

impl Core {
    fn send(&self, command: Command) -> bool {
        // The engine is held across the send, so no new connection replaces the replica meanwhile.
        let engine = lock(&self.engine);
        hand_over(engine.as_deref(), &mut lock(&self.replica).state, command)
    }
}

/// Whether `engine` took the command. One nobody could take is a connection that is not there: the
/// views show the link, and the person tries again.
fn hand_over(engine: Option<&Engine>, state: &mut State, command: Command) -> bool {
    let taken = engine.is_some_and(|engine| engine.send_for(state, command).is_ok());
    if !taken {
        soyeht_platform::log::event("android.command_dropped", &[]);
    }
    taken
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overview::Link;
    use soyeht_client::{HarnessList, streams::StreamOutput};
    use soyeht_protocol::{
        ErrorKind,
        client_policy::{DEVICE_CONNECTION_LIMIT, DEVICE_REVOKED},
    };
    use std::path::PathBuf;

    struct Silent;

    impl Listener for Silent {
        fn changed(&self) {}
    }

    impl PairingListener for Silent {
        fn fingerprint(&self, _fingerprint: String) {}
        fn waiting_for_approval(&self) {}
    }

    #[test]
    fn a_new_core_is_connecting_and_has_nothing_to_show() {
        let core = Core::new(Arc::new(Silent));
        let overview = core.overview();
        assert!(matches!(overview.link, Link::Connecting));
        assert!(overview.workspaces.is_empty());
        assert!(core.terminal("pane".to_owned()).is_none());
        assert!(core.conversation("pane".to_owned()).is_none());
    }

    #[test]
    fn a_device_name_is_the_maker_and_model_cut_to_what_the_engine_takes() {
        assert_eq!(
            device_name("Google".to_owned(), "Pixel 8".to_owned()),
            "Google Pixel 8"
        );
        assert_eq!(device_name(String::new(), "Pixel".to_owned()), "Pixel");
        let long = device_name("é".repeat(100), "é".repeat(100));
        assert!(
            long.len() <= limits::DEVICE_NAME_BYTES && long.len() > limits::DEVICE_NAME_BYTES - 2
        );
        assert!(long.is_char_boundary(long.len()));
    }

    /// Access for an engine that nothing listens for: the engine keeps trying to connect.
    const UNREACHABLE: &str = r#"{"engine_id":"6f1e2d3c-4b5a-4978-8a6b-5c4d3e2f1a0b",
        "device_id":"0c9b6a52-1b2f-4f6e-9d3a-7a1e5f4b8c10","address":"127.0.0.1:1","token":"t",
        "key":"BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=",
        "engine_key":"0EqyMnQrtKs6E2i9RhXk5tAiSrcaAWuvhSCjMsl3hzc="}"#;

    fn until(what: &str, ready: impl Fn() -> bool) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !ready() {
            assert!(std::time::Instant::now() < deadline, "{what}");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    #[test]
    fn a_connection_that_ends_leaves_no_thread_and_no_listener_behind_and_shows_nothing() {
        let listener = Arc::new(Silent);
        let core = Core::new(Arc::clone(&listener) as Arc<dyn Listener>);
        // The test, the core, and nothing else.
        assert_eq!(Arc::strong_count(&listener), 2);
        for _ in 0..3 {
            core.connect(UNREACHABLE.to_owned()).unwrap();
            until("the core never said the engine was unreachable", || {
                matches!(core.overview().link, Link::Disconnected { .. })
            });
            assert!(core.overview().workspaces.is_empty());
            core.disconnect();
            // The event thread, which holds a clone of the listener, has ended and let go of the engine.
            until(
                "the event thread of the connection is still running",
                || Arc::strong_count(&listener) == 2,
            );
        }
        // A core that is dropped with a connection open lets go of everything too.
        core.connect(UNREACHABLE.to_owned()).unwrap();
        drop(core);
        until("a dropped core left its event thread running", || {
            Arc::strong_count(&listener) == 1
        });
    }

    #[test]
    fn a_harness_list_asked_for_again_says_that_it_loads() {
        let core = Core::new(Arc::new(Silent));
        let (engine, _inbox) = Engine::start(PathBuf::from("no-engine.sock"));
        *lock(&core.engine) = Some(Arc::new(engine));
        {
            let state = &mut lock(&core.replica).state;
            state.apply(Event::Connected(Default::default()));
            state.apply(Event::HarnessesFailed);
            assert_eq!(state.harness_list(None), HarnessList::Failed);
        }
        core.load_harnesses(false);
        let listed = lock(&core.replica).state.harness_list(None);
        assert_eq!(listed, HarnessList::Loading);
    }

    #[test]
    fn disconnecting_forgets_what_the_replica_held() {
        let core = Core::new(Arc::new(Silent));
        let created = Event::Notification {
            name: soyeht_protocol::EventName::WorkspaceCreated,
            params: serde_json::json!({"eventId":"1","at":"now","workspace":{
                "workspaceId":"w1","name":"api","path":"/work","layout":{}}}),
        };
        lock(&core.replica).state.apply(created);
        assert_eq!(core.overview().workspaces.len(), 1);
        core.disconnect();
        assert!(core.overview().workspaces.is_empty());
        assert!(matches!(core.overview().link, Link::Connecting));
    }

    fn problem(cause: ErrorKind) -> Event {
        let cause = serde_json::to_value(cause).unwrap();
        Event::Problem {
            cause: cause.as_str().unwrap().to_owned(),
            message: "The engine's own words".to_owned(),
        }
    }

    fn link(replica: &Replica) -> Link {
        overview::overview(&replica.state, replica.refused.as_deref()).link
    }

    #[test]
    fn only_a_refused_access_shows_the_refusal_not_a_connection_limit() {
        let after = |cause: ErrorKind| {
            let mut replica = Replica::default();
            replica.take(Event::Disconnected(DEVICE_CONNECTION_LIMIT.to_owned()));
            replica.take(problem(cause));
            link(&replica)
        };
        assert!(matches!(
            after(ErrorKind::Unauthorized),
            Link::AccessRefused { reason } if reason == DEVICE_REVOKED
        ));
        assert!(matches!(
            after(ErrorKind::ConnectionLimitReached),
            Link::Disconnected { reason } if reason == DEVICE_CONNECTION_LIMIT
        ));
    }

    /// The history of a terminal nobody looks at waits, up to what may wait (ADR 0224).
    #[test]
    fn the_history_of_a_hidden_terminal_is_drawn_when_more_of_it_waits_than_may() {
        let mut replica = Replica::default();
        let pane = serde_json::json!({
            "paneId": "t", "workspaceId": "w", "name": "t", "cwd": "/work", "mode": "terminal",
            "state": "idle", "source": "none", "confidence": 0.0, "phrase": "", "generation": 1,
            "cols": 80, "rows": 24, "record": false
        });
        replica.take(Event::Connected(soyeht_client::Snapshot {
            panes: vec![serde_json::from_value(pane).unwrap()],
            ..soyeht_client::Snapshot::default()
        }));
        let pane_id = || "t".to_owned();
        let size = Some((24, 120));
        replica.take(Event::Terminal(StreamOutput::WrittenAt {
            pane_id: pane_id(),
            size,
        }));
        let drawn = |replica: &Replica| {
            let screen = replica.state.screen("t").unwrap();
            screen.contents().contains("line")
        };
        let bytes = b"line\r\n".repeat(limits::TAIL_BYTES / 10);
        for expected in [false, false, true] {
            replica.take(Event::Terminal(StreamOutput::Bytes {
                pane_id: pane_id(),
                bytes: bytes.clone(),
            }));
            assert_eq!(drawn(&replica), expected);
        }
    }

    #[test]
    fn a_device_that_is_accepted_again_is_no_longer_refused() {
        let mut replica = Replica::default();
        replica.take(problem(ErrorKind::Unauthorized));
        assert!(matches!(link(&replica), Link::AccessRefused { .. }));
        replica.take(Event::Connected(soyeht_client::Snapshot::default()));
        assert!(matches!(link(&replica), Link::Connected));
        replica.take(Event::Disconnected("lost".to_owned()));
        assert!(matches!(link(&replica), Link::Disconnected { .. }));
    }

    #[test]
    fn a_cancelled_pairing_is_told_as_cancelled() {
        let core = Core::new(Arc::new(Silent));
        core.cancel_pairing();
        // Nothing waits: the next pairing starts afresh and a bad link is still a bad link.
        assert!(matches!(
            core.pair(
                "not a link".to_owned(),
                "Phone".to_owned(),
                Arc::new(Silent)
            ),
            Err(CoreError::Failed { .. })
        ));
        assert_eq!(
            CoreError::from(Error::Pairing(PairingFailure::Cancelled)).to_string(),
            "Pairing was cancelled."
        );
        assert!(matches!(
            CoreError::from(Error::Pairing(PairingFailure::Cancelled)),
            CoreError::Cancelled
        ));
    }

    #[test]
    fn a_text_that_is_not_a_pairing_link_is_refused_in_words() {
        let core = Core::new(Arc::new(Silent));
        let refused = core.pair(
            "https://example.com".to_owned(),
            "Phone".to_owned(),
            Arc::new(Silent),
        );
        assert!(matches!(
            refused,
            Err(CoreError::Failed { reason }) if reason.contains("pairing link")
        ));
    }

    #[test]
    fn saved_access_that_is_not_access_asks_to_pair_again() {
        let core = Core::new(Arc::new(Silent));
        assert!(matches!(
            core.connect("not json".to_owned()),
            Err(CoreError::PairAgain { .. })
        ));
    }

    fn connected_agent(core: &Core, pane_id: &str) {
        let pane = serde_json::json!({
            "paneId": pane_id, "workspaceId": "w", "name": "Agent", "cwd": "/work",
            "mode": "agent", "state": "idle", "source": "none", "confidence": 0.0,
            "phrase": "", "generation": 1, "cols": 80, "rows": 24, "record": false
        });
        lock(&core.replica).take(Event::Connected(soyeht_client::Snapshot {
            panes: vec![serde_json::from_value(pane).unwrap()],
            ..soyeht_client::Snapshot::default()
        }));
    }

    fn failed_prompt(pane_id: &str, text: &str, error: &Error) -> Event {
        Command::Prompt {
            pane_id: pane_id.to_owned(),
            text: text.to_owned(),
            attachments: Vec::new(),
            typed: Some(text.to_owned()),
        }
        .failure(error)
        .unwrap()
    }

    #[test]
    fn a_refused_prompt_comes_back_once_with_its_text() {
        let core = Core::new(Arc::new(Silent));
        connected_agent(&core, "a");
        lock(&core.replica).take(failed_prompt("a", "hello", &Error::Invalid("refused")));
        assert_eq!(
            core.take_returned_prompts(),
            vec![ReturnedPrompt {
                pane_id: "a".to_owned(),
                text: "hello".to_owned(),
            }]
        );
        assert!(core.take_returned_prompts().is_empty());
    }

    #[test]
    fn a_prompt_failing_on_disconnect_comes_back_after_the_state_was_emptied() {
        let core = Core::new(Arc::new(Silent));
        connected_agent(&core, "a");
        lock(&core.replica).take(failed_prompt("a", "first", &Error::Disconnected));
        lock(&core.replica).take(Event::Disconnected("lost".to_owned()));
        assert!(core.overview().workspaces.is_empty());
        assert_eq!(
            core.take_returned_prompts(),
            vec![ReturnedPrompt {
                pane_id: "a".to_owned(),
                text: "first".to_owned(),
            }]
        );
        assert!(core.take_returned_prompts().is_empty());

        // A prompt whose failure arrives after Disconnected already emptied state comes back too.
        lock(&core.replica).take(failed_prompt("a", "second", &Error::Disconnected));
        assert_eq!(
            core.take_returned_prompts(),
            vec![ReturnedPrompt {
                pane_id: "a".to_owned(),
                text: "second".to_owned(),
            }]
        );
        assert!(core.take_returned_prompts().is_empty());
    }

    #[test]
    fn send_prompt_answers_false_with_no_connection() {
        let core = Core::new(Arc::new(Silent));
        assert!(!core.send_prompt("a".to_owned(), "hello".to_owned()));
        assert!(!core.send_prompt("a".to_owned(), "  \n".to_owned()));
    }

    #[test]
    fn a_question_can_be_answered_again_only_when_its_answer_failed() {
        let core = Core::new(Arc::new(Silent));
        let waiting = |core: &Core| !lock(&core.replica).answered.is_empty();
        // Nothing takes the answer: the question is as it was.
        core.answer_permission("a".to_owned(), "req".to_owned(), "allow".to_owned());
        assert!(!waiting(&core));
        for failure in [
            problem(ErrorKind::NotFound),
            Event::Disconnected("lost".to_owned()),
        ] {
            lock(&core.replica).answered.insert("req".to_owned());
            lock(&core.replica).take(Event::Connected(soyeht_client::Snapshot::default()));
            assert!(waiting(&core));
            lock(&core.replica).take(failure);
            assert!(!waiting(&core));
        }
    }
}
