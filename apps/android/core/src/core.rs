//! The object the Kotlin app holds: it pairs, connects as a device, keeps the replica the desktop
//! client keeps, and answers the views' questions from it.

use crate::{
    CoreError,
    composer::{self, ComposerControls, HarnessChoices},
    conversation::{self, Conversation},
    overview::{self, Overview},
    terminal::{self, KeyPress, TerminalFrame, TerminalScroll},
    usage::{self, UsageGauge},
};
use soyeht_client::{
    Command, Effect, Engine, Error, Event, PackageFolder, State,
    device::{self, Cancel, Credential, PairingFailure},
    keys,
    screen::mouse,
    state::Connection,
    terminal_input::Typed,
};
use soyeht_protocol::{
    EventName, PaneState,
    client_policy::{
        CLIENT_NAME_ANDROID, CLIENT_NAME_ANDROID_DEV, PAIRING_CODE_INSTRUCTION,
        PAIRING_CODE_MISMATCH, PAIRING_CODE_TITLE,
    },
    limits, pairing_link,
};
use std::{
    collections::{HashMap, HashSet},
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
    /// The code to type on a computer that asks for one, and the words around it.
    fn approval_code(&self, code: ApprovalCode);
    /// The computer has the proof and waits for the person to allow access.
    fn waiting_for_approval(&self);
}

/// What the phone shows when the computer asks the person to type a code (ADR 0164): the title, the
/// code, what to do with it, and what to do when the comparison code after it does not match.
#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct ApprovalCode {
    pub code: String,
    pub title: String,
    pub instruction: String,
    pub mismatch: String,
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

/// A composer action sent for a pane and waiting for the engine's first word.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Pending {
    /// Ended by `PaneHarnessSwitchStarted`, `PaneHarnessSwitchDone`, or `PaneHarnessSwitchFailed`
    /// for `to`, `PaneClosed`, `Event::SwitchRefused`, `Event::Disconnected`, or `Event::Connected`.
    Switch { to: String },
    /// Ended by `PaneConfigChanged` or `PaneConfigFailed` for `config_id`, `PaneClosed`, a
    /// `PaneUpdated` carrying `agent.operation`, `Event::Problem`, `Event::Disconnected`, or
    /// `Event::Connected`.
    Config { config_id: String },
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
    /// Panes with a harness switch or config change on its way (see [`Pending`]).
    pending: HashMap<String, Pending>,
    /// "Check agents again" is on its way. It is the last read sent, so it ends with the answer
    /// that leaves none on its way, or with the connection.
    rescanning_harnesses: bool,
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
        // A failed answer is not named, and a new snapshot carries only questions still open.
        match &event {
            Event::Disconnected(_) | Event::Connected(_) => {
                self.answered.clear();
                self.pending.clear();
                self.rescanning_harnesses = false;
            }
            Event::Problem { .. } => {
                self.answered.clear();
                self.pending
                    .retain(|_, kind| !matches!(kind, Pending::Config { .. }));
            }
            Event::SwitchRefused { pane_id, .. } => {
                if matches!(self.pending.get(pane_id), Some(Pending::Switch { .. })) {
                    self.pending.remove(pane_id);
                }
            }
            Event::Notification { name, params } => {
                if let Some(pane_id) = params.get("paneId").and_then(|value| value.as_str()) {
                    match name {
                        EventName::PaneHarnessSwitchStarted
                        | EventName::PaneHarnessSwitchDone
                        | EventName::PaneHarnessSwitchFailed => {
                            if let Some(Pending::Switch { to }) = self.pending.get(pane_id)
                                && params.get("toHarness").and_then(|v| v.as_str())
                                    == Some(to.as_str())
                            {
                                self.pending.remove(pane_id);
                            }
                        }
                        EventName::PaneConfigChanged | EventName::PaneConfigFailed => {
                            if let Some(Pending::Config { config_id }) = self.pending.get(pane_id)
                                && params.get("configId").and_then(|v| v.as_str())
                                    == Some(config_id.as_str())
                            {
                                self.pending.remove(pane_id);
                            }
                        }
                        EventName::PaneClosed => {
                            self.pending.remove(pane_id);
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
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
        self.rescanning_harnesses &= self.state.is_reading_harnesses();
        if !self.pending.is_empty() {
            self.pending.retain(|id, kind| {
                self.state
                    .pane(id)
                    .and_then(|pane| pane.agent.as_ref())
                    .is_some_and(|agent| {
                        !matches!(kind, Pending::Config { .. }) || agent.operation.is_none()
                    })
            });
        }
        if !self.answered.is_empty() {
            let open: HashSet<&str> = self
                .state
                .workspaces()
                .iter()
                .flat_map(|workspace| self.state.panes_of(&workspace.workspace_id))
                .filter_map(|pane| {
                    self.state
                        .agent(&pane.pane_id)
                        .and_then(|view| view.permission.as_ref())
                        .map(|request| request.request_id.as_str())
                })
                .collect();
            self.answered.retain(|id| open.contains(id.as_str()));
        }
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

#[derive(Default)]
struct PairingSlot {
    /// Highest attempt started or cancelled; an older attempt is already cancelled.
    latest: u64,
    cancel: Arc<Cancel>,
}

#[derive(uniffi::Object)]
pub struct Core {
    listener: Arc<dyn Listener>,
    replica: Arc<Mutex<Replica>>,
    engine: Mutex<Option<Arc<Engine>>>,
    /// Ends the pairing that is waiting, if there is one.
    pairing: Mutex<PairingSlot>,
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
        attempt: u64,
        link: String,
        device_name: String,
        listener: Arc<dyn PairingListener>,
    ) -> Result<String, CoreError> {
        let cancel = Arc::new(Cancel::default());
        // Stop any older pairing still waiting, and refuse an attempt already superseded.
        let previous = {
            let mut slot = lock(&self.pairing);
            if attempt <= slot.latest {
                return Err(CoreError::Cancelled);
            }
            slot.latest = attempt;
            std::mem::replace(&mut slot.cancel, Arc::clone(&cancel))
        };
        previous.stop();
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
                device::Progress::ApprovalCode(code) => listener.approval_code(ApprovalCode {
                    code,
                    title: PAIRING_CODE_TITLE.to_owned(),
                    instruction: PAIRING_CODE_INSTRUCTION.to_owned(),
                    mismatch: PAIRING_CODE_MISMATCH.to_owned(),
                }),
                device::Progress::WaitingForApproval => listener.waiting_for_approval(),
            },
            &cancel,
        )?;
        Ok(credential.to_json()?)
    }

    /// Gives up a pairing that is waiting for the person: it ends at once, and never returns access.
    pub fn cancel_pairing(&self, attempt: u64) {
        let mut slot = lock(&self.pairing);
        if attempt < slot.latest {
            return;
        }
        slot.latest = attempt;
        slot.cancel.stop();
    }

    /// Connects with saved access and keeps connecting until `disconnect`.
    pub fn connect(&self, credential: String) -> Result<(), CoreError> {
        let credential = Credential::from_json(&credential).map_err(|error| match error {
            Error::Json(_) => CoreError::PairAgain {
                reason: PairingFailure::PairAgain.to_string(),
            },
            other => other.into(),
        })?;
        let (mine, weak, inbox) = {
            let mut slot = lock(&self.engine);
            let mine = self.reset_slot(&mut slot);
            let (engine, inbox) =
                Engine::start_device(credential, CLIENT, None, PackageFolder::Profile);
            let engine = Arc::new(engine);
            // The thread below holds the engine weakly: the engine's workers hold the other end of
            // its queue, so a strong hold would keep both alive for ever.
            let weak = Arc::downgrade(&engine);
            *slot = Some(engine);
            (mine, weak, inbox)
        };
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
                if !finish_effects(effects, mine, &epoch, &replica, &engine, listener.as_ref()) {
                    break;
                }
            }
        });
        self.listener.changed();
        Ok(())
    }

    /// Ends the connection and forgets what it held.
    pub fn disconnect(&self) {
        {
            let mut slot = lock(&self.engine);
            self.reset_slot(&mut slot);
        }
        self.listener.changed();
    }

    pub fn overview(&self) -> Overview {
        let replica = lock(&self.replica);
        overview::overview(&replica.state, replica.refused.as_deref())
    }

    /// The screen of a terminal pane, at the size the pane has on the computer. The phone never
    /// asks the computer to resize it (ADR 0013).
    pub fn terminal(&self, pane_id: String) -> Option<TerminalFrame> {
        let mut replica = lock(&self.replica);
        let live = terminal_is_live(&replica.state, &pane_id);
        replica
            .state
            .shown_screen(&pane_id)
            .map(|screen| terminal::frame(screen, live))
    }

    /// Scrolls a terminal pane by `lines` (positive toward older lines), or returns to the live
    /// bottom when `to_bottom` is true. When the pane is live, `allow_program` is true, and the
    /// program takes the mouse or uses the alternate screen, sends wheel reports or arrow keys
    /// instead. Returns how many lines were taken and whether the view shows history afterward.
    pub fn scroll_terminal(
        &self,
        pane_id: String,
        lines: f32,
        row: u32,
        column: u32,
        to_bottom: bool,
        allow_program: bool,
    ) -> TerminalScroll {
        let (scroll, moved) = {
            let engine = lock(&self.engine);
            let mut replica = lock(&self.replica);
            let live = terminal_is_live(&replica.state, &pane_id);
            let Some(screen) = replica.state.screen_mut(&pane_id) else {
                return TerminalScroll {
                    consumed: 0.0,
                    scrolled_back: false,
                };
            };
            let mut input = None;
            let (consumed, moved) = if to_bottom {
                let moved = screen.scrolled_back();
                screen.scroll_to_bottom();
                (0.0, moved)
            } else if !(live && screen.takes_wheel()) {
                screen.scroll_history(lines)
            } else if allow_program && lines.is_finite() {
                let cell = [row, column].map(|at| u16::try_from(at).unwrap_or(u16::MAX));
                let keys = keys::Modifiers::default();
                if let mouse::WheelOutcome::Send(bytes) =
                    mouse::wheel(screen, lines, true, keys, Some(cell.into()))
                {
                    input = Some(bytes);
                }
                (lines, false)
            } else {
                (0.0, false)
            };
            let scrolled_back = screen.scrolled_back();
            if let Some(bytes) = input {
                let input = Command::Input { pane_id, bytes };
                hand_over(engine.as_deref(), &mut replica.state, input);
            }
            let scroll = TerminalScroll {
                consumed,
                scrolled_back,
            };
            (scroll, moved)
        };
        if moved {
            self.listener.changed();
        }
        scroll
    }

    /// Text the person typed into a terminal pane.
    pub fn type_text(&self, pane_id: String, text: String) {
        self.type_into(&pane_id, |_| Some(text.into_bytes()));
    }

    /// A key that is not text: Enter, an arrow, Escape, a Control combination.
    pub fn press_key(&self, pane_id: String, press: KeyPress) {
        self.type_into(&pane_id, |state| {
            state
                .screen(&pane_id)
                .and_then(|screen| terminal::encode(&press, screen))
        });
    }

    /// Pasted text, wrapped for programs that asked for bracketed paste.
    pub fn paste(&self, pane_id: String, text: String) {
        self.type_into(&pane_id, |state| {
            let bracketed = state
                .screen(&pane_id)
                .is_some_and(|screen| screen.bracketed_paste());
            Some(keys::paste(&text, bracketed))
        });
    }

    pub fn conversation(&self, pane_id: String) -> Option<Conversation> {
        let replica = lock(&self.replica);
        conversation::conversation(&replica.state, &replica.answered, &pane_id)
    }

    /// Asks the engine for the usage of every provider. The answer reaches `usage_gauges` through the replica.
    pub fn load_usage(&self) {
        self.send(Command::LoadUsage);
    }

    /// The usage ring of every provider the engine meters: the rings of the app rail.
    pub fn usage_gauges(&self) -> Vec<UsageGauge> {
        usage::gauges(&lock(&self.replica).state)
    }

    /// The controls under the message field of an agent pane: the harness chip, and the model, effort
    /// and permission menus the session offers.
    pub fn composer(&self, pane_id: String) -> Option<ComposerControls> {
        let replica = lock(&self.replica);
        let pending = replica.pending.get(&pane_id);
        composer::composer(&replica.state, &pane_id, pending)
    }

    /// The harnesses an agent pane can be switched to, laid out as the new-agent picker lays them out.
    pub fn harness_choices(&self, pane_id: String) -> Option<HarnessChoices> {
        let replica = lock(&self.replica);
        composer::harness_choices(&replica.state, &pane_id, replica.rescanning_harnesses)
    }

    /// Asks the engine for the harnesses it can start; `rescan` reads the machine's environment again
    /// first. The answer reaches `harness_choices` through the replica.
    pub fn load_harnesses(&self, rescan: bool) {
        let changed = {
            let engine = lock(&self.engine);
            let mut replica = lock(&self.replica);
            if replica.rescanning_harnesses {
                return;
            }
            let sent = hand_over(
                engine.as_deref(),
                &mut replica.state,
                Command::LoadHarnesses { rescan },
            );
            if sent && rescan {
                replica.rescanning_harnesses = true;
            }
            sent
        };
        self.notify_if(changed);
    }

    /// Chooses a value of one of the session's menus (model, effort, permission mode).
    pub fn choose_option(&self, pane_id: String, config_id: String, value: String) {
        let changed = {
            let engine = lock(&self.engine);
            let mut replica = lock(&self.replica);
            if composer::configuring(&replica.state, &pane_id, replica.pending.get(&pane_id)) {
                return;
            }
            let command = Command::SetConfig {
                pane_id: pane_id.clone(),
                config_id: config_id.clone(),
                value,
            };
            let sent = hand_over(engine.as_deref(), &mut replica.state, command);
            if sent {
                replica
                    .pending
                    .insert(pane_id, Pending::Config { config_id });
            }
            sent
        };
        self.notify_if(changed);
    }

    /// Restarts the pane on another harness and hands the conversation over, when it may be: a switch
    /// that is not allowed now (disconnected, a change in flight, one running, a harness that cannot
    /// start) is not sent.
    pub fn switch_harness(&self, pane_id: String, harness: String) {
        let changed = {
            let engine = lock(&self.engine);
            let mut replica = lock(&self.replica);
            let Some(command) = composer::switch_command(
                &replica.state,
                &pane_id,
                &harness,
                replica.pending.get(&pane_id),
            ) else {
                return;
            };
            let sent = hand_over(engine.as_deref(), &mut replica.state, command);
            if sent {
                replica
                    .pending
                    .insert(pane_id, Pending::Switch { to: harness });
            }
            sent
        };
        self.notify_if(changed);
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
        let changed = {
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
            hand_over(engine.as_deref(), &mut replica.state, answer)
                && replica.answered.insert(request_id)
        };
        self.notify_if(changed);
    }

    /// The pane the person looks at takes the keyboard on the computer too.
    pub fn focus(&self, pane_id: String) {
        {
            let engine = lock(&self.engine);
            let mut replica = lock(&self.replica);
            replica.state.focus_pane(&pane_id);
            if let Some(command) = replica.state.refill_transcript(&pane_id) {
                hand_over(engine.as_deref(), &mut replica.state, command);
            }
            hand_over(
                engine.as_deref(),
                &mut replica.state,
                Command::Focus { pane_id },
            );
        }
        self.listener.changed();
    }
}

impl Core {
    /// Ends the connection in `slot`, if there is one, and gives the number of the next.
    fn reset_slot(&self, slot: &mut Option<Arc<Engine>>) -> u64 {
        // The epoch moves on, so what the old connection still says is not applied.
        let epoch = self.epoch.fetch_add(1, Ordering::AcqRel) + 1;
        if let Some(engine) = slot.take() {
            engine.stop();
        }
        *lock(&self.replica) = Replica::default();
        epoch
    }

    fn notify_if(&self, changed: bool) {
        if changed {
            self.listener.changed();
        }
    }

    fn type_into(&self, pane_id: &str, bytes: impl FnOnce(&State) -> Option<Vec<u8>>) {
        let notify = {
            let engine = lock(&self.engine);
            let mut replica = lock(&self.replica);
            let bytes = if replica.state.connection != Connection::Connected {
                Vec::new()
            } else {
                let Some(bytes) = bytes(&replica.state) else {
                    return;
                };
                bytes
            };
            match replica.state.type_into_terminal(pane_id, bytes) {
                Typed::Send { command, redraw } => {
                    hand_over(engine.as_deref(), &mut replica.state, command);
                    redraw
                }
                Typed::Refused => true,
            }
        };
        if notify {
            self.listener.changed();
        }
    }

    fn send(&self, command: Command) -> bool {
        // The engine is held across the send, so no new connection replaces the replica meanwhile.
        let engine = lock(&self.engine);
        hand_over(engine.as_deref(), &mut lock(&self.replica).state, command)
    }
}

fn terminal_is_live(state: &State, pane_id: &str) -> bool {
    state.connection == Connection::Connected
        && state
            .pane(pane_id)
            .is_some_and(|pane| pane.state != PaneState::Dead)
}

/// Whether `engine` took the command. When an engine refuses one its line stopped answering, so
/// we ask it to resync and reconnect; with no engine, the views already show the link.
fn hand_over(engine: Option<&Engine>, state: &mut State, command: Command) -> bool {
    let taken = match engine {
        Some(engine) if engine.send_for(state, command).is_ok() => true,
        Some(engine) => {
            engine.resync();
            false
        }
        None => false,
    };
    if !taken {
        soyeht_platform::log::event("android.command_dropped", &[]);
    }
    taken
}

/// Sends what an event asks for and tells the screen of the change; false when a newer connection
/// has taken the place of this one, number `mine`.
fn finish_effects(
    effects: Vec<Effect>,
    mine: u64,
    epoch: &AtomicU64,
    replica: &Mutex<Replica>,
    engine: &Engine,
    listener: &dyn Listener,
) -> bool {
    for effect in effects {
        for command in effect.commands() {
            let sent = {
                let mut replica = lock(replica);
                // A newer connection has a replica of its own, which waits for
                // nothing this one asks.
                if epoch.load(Ordering::Acquire) != mine {
                    return false;
                }
                engine.send_for(&mut replica.state, command)
            };
            // A command the queue refuses is a connection that stopped answering; the
            // engine reconnects and the replica starts again from a snapshot.
            if sent.is_err() && epoch.load(Ordering::Acquire) == mine {
                engine.resync();
            }
        }
        if epoch.load(Ordering::Acquire) != mine {
            return false;
        }
        if matches!(effect, Effect::Resync) {
            engine.resync();
        }
    }
    if epoch.load(Ordering::Acquire) != mine {
        return false;
    }
    listener.changed();
    true
}

#[cfg(test)]
mod sync_tests;
#[cfg(test)]
mod tests;
