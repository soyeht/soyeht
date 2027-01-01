//! Pairing a phone with this computer (ADR 0164): the window the engine opens, the requests that
//! come in on it, the code the person types for each, and the devices already paired. It is a plain
//! value that applies the engine's events and the answers to its own commands, so every rule here
//! is testable without a window or a connection.
//!
//! The engine binds a pairing window to the connection that opened it and lets only that
//! connection decide the requests that come in on it. The client has one connection, so the sheet
//! keeps it for the whole pairing; when it is lost the window and its requests are lost with it,
//! and the pairing starts again on the next one ([`Pairing::adopt`]).

mod commands;
pub mod copy;
mod notice;
mod qr;
#[cfg(test)]
mod tests;

pub use commands::{Command, TypedCode, run};
pub use notice::DevicePanes;
pub use qr::{Matrix, QUIET_ZONE};

use crate::{Error, timestamp};
use serde_json::Value;
use soyeht_protocol::{
    Device, DeviceKind, DevicePairPending, DevicePairRequestedEvent, DevicePairStartResult,
    DevicePairTailnetChangedEvent, DevicePairedEvent, DeviceRevokedEvent, EngineCapability,
    EngineReachability, ErrorKind, PairResultEvent, Pane, approval_code, limits, pairing_link,
};

/// The window the engine opened for a phone to scan.
#[derive(Clone, PartialEq)]
pub struct Offer {
    /// The code to draw; none when the engine's text is longer than any QR code holds.
    pub matrix: Option<Matrix>,
    /// The link, for the person to copy.
    pub link: String,
    /// When the window ends, in seconds since the epoch.
    pub expires_at: f64,
    /// Why a phone cannot reach this computer, when it cannot.
    pub problem: Option<String>,
    /// The engine refused a pairing because the tailnet or this computer's node is not what the
    /// first pairing pinned, and waits for the person to confirm it.
    pub tailnet: Option<TailnetChange>,
}

/// A tailnet change the engine waits for the person to confirm, as it was shown to them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TailnetChange {
    /// The tailnet the refused pairing saw, for the person to compare; never trusted.
    pub name: Option<String>,
    /// The engine's name for that identity, which the confirmation sends back so that it pins what
    /// was shown. An engine that sends none confirms whatever it refused last.
    pub pin: Option<String>,
}

/// The window's code is the secret of the link: nothing prints it.
impl std::fmt::Debug for Offer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Offer")
            .field("expires_at", &self.expires_at)
            .finish_non_exhaustive()
    }
}

impl Offer {
    /// The offer an engine's answer makes, at `now`. A window whose end the engine wrote in a form
    /// that cannot be read ends at the contract's length from now.
    pub fn of(started: DevicePairStartResult, now: f64) -> Self {
        let text = started.qr.as_deref().unwrap_or(&started.uri);
        Self {
            matrix: Matrix::encode(text),
            link: started.uri.clone(),
            expires_at: timestamp::seconds_since_epoch(&started.expires_at)
                .unwrap_or(now + limits::PAIRING_WINDOW_SECONDS as f64),
            problem: started
                .reachability
                .as_ref()
                .and_then(copy::reachability_problem),
            tailnet: (started.tailnet_changed == Some(true)).then_some(TailnetChange {
                name: started.tailnet_name,
                pin: started.tailnet_pin,
            }),
        }
    }
}

/// Why the engine did not do what was asked, in its words.
#[derive(Debug, Clone, PartialEq)]
pub struct Refusal {
    /// The engine's kind, none for a failure of the connection itself.
    pub kind: Option<ErrorKind>,
    pub message: String,
}

impl Refusal {
    pub fn of(error: &Error) -> Self {
        Self {
            kind: match error {
                Error::Remote(refusal) => Some(refusal.data.kind.clone()),
                _ => None,
            },
            message: error.to_string(),
        }
    }
}

/// Where the sheet is.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Phase {
    /// The sheet is closed. A window opened before may still be live on the engine.
    #[default]
    Closed,
    /// A window was asked for; `ticket` names the attempt.
    Starting {
        ticket: u64,
    },
    Showing(Offer),
    /// The engine did not open a window: where it cannot pair, its refusal says why.
    Refused(Refusal),
    /// The window ran out.
    Expired,
    /// The connection was lost with the sheet open: the window went with it.
    Interrupted,
}

/// A request to pair, waiting for the person.
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub request_id: String,
    pub device_name: String,
    pub fingerprint: String,
    /// What the device says it is; none when it says nothing (a phone paired before the engine kept
    /// a kind). Nothing is granted or refused by it (ADR 0180).
    pub kind: Option<DeviceKind>,
    /// The short code both screens show (ADR 0152); none when the fingerprint has none, and such
    /// a request can only be denied.
    pub comparison: Option<String>,
    /// The answer to what the person did is awaited.
    pub deciding: bool,
    /// What to tell the person about it: why a code was not taken, or why the request is over.
    pub note: Option<String>,
    /// The request is over, so it offers nothing but to be dismissed.
    pub closed: bool,
}

impl Request {
    fn new(
        request_id: String,
        device_name: String,
        fingerprint: String,
        kind: Option<DeviceKind>,
    ) -> Self {
        Self {
            comparison: pairing_link::comparison_code(&fingerprint),
            request_id,
            device_name,
            fingerprint,
            kind,
            deciding: false,
            note: None,
            closed: false,
        }
    }
}

/// Why a decision was not sent: nothing went to the engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rejected {
    /// There is no such request, or it is over, or its answer is awaited.
    Unavailable,
    /// The request has no short code to compare, so it cannot be allowed.
    NoComparison,
    /// What was typed is not six digits. The request says so; the engine is not asked.
    MalformedCode,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Started {
        ticket: u64,
        offer: Offer,
    },
    StartFailed {
        ticket: u64,
        refusal: Refusal,
    },
    Decided {
        request_id: String,
        approved: bool,
    },
    DecideFailed {
        request_id: String,
        refusal: Refusal,
    },
    /// The device is revoked; `left_open` of the panes the person chose to close could not be.
    Revoked {
        device_id: String,
        /// How many of its panes would not close; `None` when they could not be listed.
        left_open: Option<usize>,
    },
    RevokeFailed {
        device_id: String,
        refusal: Refusal,
    },
    /// The devices added since the notice was last dismissed.
    Noticed {
        devices: Vec<Device>,
    },
    NoticeDismissed {
        through: String,
    },
    NoticeFailed {
        refusal: Refusal,
    },
    /// The panes `device_id` made, for the question before it is revoked.
    PanesListed {
        device_id: String,
        panes: Vec<Pane>,
    },
    PanesFailed {
        device_id: String,
        refusal: Refusal,
    },
}

#[derive(Debug, Clone, Default)]
pub struct Pairing {
    /// The engine asks for the person's code (`pairing-code`).
    offers_code: bool,
    phase: Phase,
    requests: Vec<Request>,
    devices: Vec<Device>,
    /// The device the person is asked to confirm revoking.
    revoking: Option<String>,
    /// Why the last revocation failed, or a note left after one that worked ("panes left open",
    /// "could not be listed"). Only a failed revocation carries its device id, so only it clears
    /// when that device is found revoked or gone.
    revoke_failure: Option<(Option<String>, String)>,
    /// A pairing was refused because the tailnet changed, and the person has not confirmed it.
    tailnet: Option<TailnetChange>,
    /// What is known of the panes the device being revoked made.
    revoking_panes: DevicePanes,
    /// The devices added since the person last dismissed the notice.
    notice: Vec<Device>,
    /// The devices told of since the connection began: the list that was asked for then may not
    /// have them.
    told_since: Vec<String>,
    /// Why the notice could not be read or dismissed.
    notice_failure: Option<String>,
    /// What the notification being applied asks for; its caller takes it at once.
    pending: Option<Command>,
    tickets: u64,
}

impl Pairing {
    pub fn phase(&self) -> &Phase {
        &self.phase
    }

    /// The sheet is on screen.
    pub fn shown(&self) -> bool {
        self.phase != Phase::Closed
    }

    /// The engine asks the person for the code the phone shows.
    pub fn offers_code(&self) -> bool {
        self.offers_code
    }

    pub fn requests(&self) -> &[Request] {
        &self.requests
    }

    pub fn devices(&self) -> &[Device] {
        &self.devices
    }

    /// Opens the sheet and asks for a window; with no connection it waits for the next.
    pub fn open(&mut self, connected: bool) -> Option<Command> {
        if connected {
            self.tickets += 1;
            self.phase = Phase::Starting {
                ticket: self.tickets,
            };
            Some(Command::Start {
                ticket: self.tickets,
            })
        } else {
            self.phase = Phase::Interrupted;
            None
        }
    }

    /// Takes the command that a notification asked for.
    pub fn take_command(&mut self) -> Option<Command> {
        self.pending.take()
    }

    /// The engine refused a pairing because the tailnet changed, and waits for the person.
    pub fn tailnet_changed(&self) -> bool {
        self.tailnet.is_some()
    }

    /// The change the person is asked to confirm, as it was shown to them.
    pub fn tailnet_change(&self) -> Option<&TailnetChange> {
        self.tailnet.as_ref()
    }

    /// The person confirms the tailnet change: a new window is asked for with the confirmation,
    /// and the sheet shows its code. Only an engine that asks for the person's code reads it, and
    /// only when it said a change waits.
    pub fn confirm_tailnet(&mut self, connected: bool) -> Option<Command> {
        // One press is one window: while a window is being asked for, a second is not.
        if !(connected && self.offers_code) || matches!(self.phase, Phase::Starting { .. }) {
            return None;
        }
        let shown = self.tailnet.as_ref()?;
        let pin = shown.pin.clone();
        self.tickets += 1;
        self.phase = Phase::Starting {
            ticket: self.tickets,
        };
        Some(Command::ConfirmTailnet {
            ticket: self.tickets,
            pin,
        })
    }

    /// Closes the sheet. A request that came in stays, and waits in the list of devices.
    pub fn close(&mut self) {
        self.phase = Phase::Closed;
    }

    /// The window runs out while the sheet shows it. True when that changed what is drawn.
    pub fn tick(&mut self, now: f64) -> bool {
        match &self.phase {
            Phase::Showing(offer) if now >= offer.expires_at => {
                self.phase = Phase::Expired;
                true
            }
            _ => false,
        }
    }

    /// The sheet shows a window that is running out: it is drawn again each second.
    pub fn counting(&self) -> bool {
        matches!(self.phase, Phase::Showing(_))
    }

    /// The whole seconds the window has left.
    pub fn remaining(&self, now: f64) -> Option<u64> {
        match &self.phase {
            Phase::Showing(offer) => Some((offer.expires_at - now).max(0.0).ceil() as u64),
            _ => None,
        }
    }

    /// The connection ended: the window and its requests were bound to it, so they are gone.
    pub fn connection_lost(&mut self) {
        self.requests.clear();
        self.revoking = None;
        if self.shown() {
            self.phase = Phase::Interrupted;
        }
    }

    /// A connection began, with what its snapshot says. A pairing the lost connection left
    /// interrupted starts again on this one.
    pub fn adopt(
        &mut self,
        capabilities: &[Value],
        devices: Vec<Device>,
        requests: &[Value],
        connected: bool,
    ) -> Option<Command> {
        self.offers_code = crate::snapshot::offers(capabilities, EngineCapability::PairingCode);
        self.told_since.clear();
        self.devices = devices;
        if let Some((Some(id), _)) = &self.revoke_failure
            && !self
                .devices
                .iter()
                .any(|device| &device.device_id == id && !device.revoked)
        {
            self.revoke_failure = None;
        }
        // A request the engine lists in a form this build does not know is not a pairing to show.
        self.requests.clear();
        for value in requests {
            if let Ok(pending) = serde_json::from_value::<DevicePairPending>(value.clone()) {
                self.requests.push(Request::new(
                    pending.request_id,
                    pending.device_name,
                    pending.fingerprint,
                    pending.device_kind,
                ));
            }
        }
        (self.phase == Phase::Interrupted)
            .then(|| self.open(connected))
            .flatten()
    }

    /// Takes in a notification about devices. False when `name` is not one.
    pub fn notified(
        &mut self,
        name: &soyeht_protocol::EventName,
        params: Value,
    ) -> serde_json::Result<bool> {
        use soyeht_protocol::EventName;
        match name {
            EventName::DevicePairRequested => {
                let event: DevicePairRequestedEvent = serde_json::from_value(params)?;
                self.requests.retain(|r| r.request_id != event.request_id);
                self.requests.push(Request::new(
                    event.request_id,
                    event.device_name,
                    event.fingerprint,
                    event.device_kind,
                ));
            }
            EventName::DevicePaired => {
                let paired: DevicePairedEvent = serde_json::from_value(params)?;
                let before = self.requests.len();
                self.requests
                    .retain(|r| r.fingerprint != paired.device.fingerprint);
                if self.requests.len() < before {
                    self.finish_approved();
                }
                self.devices
                    .retain(|device| device.device_id != paired.device.device_id);
                self.added(&paired.device);
                self.devices.push(paired.device);
            }
            EventName::DeviceRevoked => {
                let revoked: DeviceRevokedEvent = serde_json::from_value(params)?;
                self.revoked(&revoked.device_id);
            }
            EventName::DevicePairTailnetChanged => {
                let told: DevicePairTailnetChangedEvent = serde_json::from_value(params)?;
                self.tailnet =
                    (self.offers_code && told.tailnet_changed).then_some(TailnetChange {
                        name: told.tailnet_name,
                        pin: told.tailnet_pin,
                    });
            }
            EventName::PairResult => {
                let result: PairResultEvent = serde_json::from_value(params)?;
                self.denied(&result);
            }
            EventName::EngineReachabilityChanged => {
                let reachability: EngineReachability = serde_json::from_value(params)?;
                if reachability.remote {
                    if matches!(self.phase, Phase::Showing(_)) {
                        self.pending = self.open(true);
                    }
                } else if let Phase::Showing(offer) = &mut self.phase {
                    offer.problem = copy::reachability_problem(&reachability);
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// The engine denied a request on its own, which it does at the third wrong code: the request
    /// is over, whatever answer the call that was refused arrives with. An allowed one is told
    /// by `device.paired`.
    fn denied(&mut self, result: &PairResultEvent) {
        if result.approved {
            return;
        }
        let Some(request) = self
            .requests
            .iter_mut()
            .find(|r| r.request_id == result.request_id)
        else {
            return;
        };
        request.closed = true;
        if request.note.is_none() {
            request.note = result.reason.clone();
        }
    }

    fn revoked(&mut self, device_id: &str) {
        for device in self.devices.iter_mut().filter(|d| d.device_id == device_id) {
            device.revoked = true;
        }
        if self.revoking.as_deref() == Some(device_id) {
            self.revoking = None;
        }
        if self
            .revoke_failure
            .as_ref()
            .is_some_and(|(id, _)| id.as_deref() == Some(device_id))
        {
            self.revoke_failure = None;
        }
        // A revoked device is no longer news.
        self.notice.retain(|device| device.device_id != device_id);
    }

    /// What the person did with a request: the command that decides it, or why none is sent.
    /// `typed` is what is in the code field; it is read, and sent, only to an engine that asks for
    /// a code, and only to allow.
    pub fn decide(
        &mut self,
        request_id: &str,
        approve: bool,
        typed: &str,
    ) -> Result<Command, Rejected> {
        let offers_code = self.offers_code;
        let request = self
            .requests
            .iter_mut()
            .find(|request| {
                request.request_id == request_id && !request.closed && !request.deciding
            })
            .ok_or(Rejected::Unavailable)?;
        let mut code = None;
        if approve {
            if request.comparison.is_none() {
                return Err(Rejected::NoComparison);
            }
            if offers_code {
                let Some(digits) = approval_code::read(typed) else {
                    request.note = Some(copy::MALFORMED_CODE.to_owned());
                    return Err(Rejected::MalformedCode);
                };
                code = Some(TypedCode::new(digits));
            }
        }
        request.deciding = true;
        request.note = None;
        Ok(Command::Decide {
            request_id: request_id.to_owned(),
            approve,
            code,
        })
    }

    /// The person dismisses a request that is over.
    pub fn dismiss(&mut self, request_id: &str) {
        self.requests
            .retain(|request| !(request.request_id == request_id && request.closed));
    }

    /// The device the person is asked to confirm revoking.
    pub fn revoking(&self) -> Option<&Device> {
        let id = self.revoking.as_deref()?;
        self.devices.iter().find(|device| device.device_id == id)
    }

    pub fn revoke_failure(&self) -> Option<&str> {
        self.revoke_failure.as_ref().map(|(_, text)| text.as_str())
    }

    pub fn dismiss_revoke_failure(&mut self) {
        self.revoke_failure = None;
    }

    pub fn cancel_revoke(&mut self) {
        self.revoking = None;
    }

    /// Takes in what the engine answered to a command, or why it did not.
    pub fn apply(&mut self, event: Event) {
        match event {
            Event::Started { ticket, offer } if self.starting(ticket) => {
                self.tailnet = offer.tailnet.clone();
                self.phase = Phase::Showing(offer);
            }
            Event::StartFailed { ticket, refusal } if self.starting(ticket) => {
                // The engine refused to confirm a change that is not the one that was shown: what
                // is shown is stale, and the next window says what waits now.
                if refusal.kind == Some(ErrorKind::TransitionRefused) {
                    self.tailnet = None;
                }
                self.phase = Phase::Refused(refusal);
            }
            // The answer of an attempt a newer one replaced, or of a sheet since closed.
            Event::Started { .. } | Event::StartFailed { .. } => {}
            Event::Decided {
                request_id,
                approved,
            } => {
                self.requests.retain(|r| r.request_id != request_id);
                if approved {
                    self.finish_approved();
                }
            }
            Event::DecideFailed {
                request_id,
                refusal,
            } => self.decision_failed(&request_id, refusal),
            Event::Revoked {
                device_id,
                left_open,
            } => {
                self.revoked(&device_id);
                let note = left_open.and_then(copy::panes_left_open).or_else(|| {
                    left_open
                        .is_none()
                        .then(|| copy::PANES_NOT_LISTED.to_owned())
                });
                self.revoke_failure = note.map(|text| (None, text));
            }
            Event::RevokeFailed {
                device_id, refusal, ..
            } => {
                self.revoke_failure = Some((
                    Some(device_id),
                    format!("{} {}", copy::REVOKE_FAILED, refusal.message),
                ));
            }
            Event::Noticed { devices } => self.notice_listed(devices),
            Event::NoticeDismissed { through } => self.notice_dismissed(&through),
            Event::NoticeFailed { refusal } => self.notice_failed(&refusal),
            Event::PanesListed { device_id, panes } => self.panes_listed(&device_id, panes),
            Event::PanesFailed { device_id, .. } => self.panes_failed(&device_id),
        }
    }

    fn starting(&self, ticket: u64) -> bool {
        self.phase == Phase::Starting { ticket }
    }

    /// The person allowed a request: the window is spent, so its code is never shown again.
    fn finish_approved(&mut self) {
        self.requests.retain(|r| !r.closed);
        if self.requests.is_empty() && self.shown() {
            self.phase = Phase::Closed;
        } else if matches!(self.phase, Phase::Showing(_)) {
            self.phase = Phase::Expired;
        }
    }

    /// A request the engine did not decide. Its refusal for a wrong code says how many tries are
    /// left, and the request stays until the engine says it denied it; a request the engine no
    /// longer holds is over.
    fn decision_failed(&mut self, request_id: &str, refusal: Refusal) {
        let Some(request) = self
            .requests
            .iter_mut()
            .find(|r| r.request_id == request_id)
        else {
            return;
        };
        request.deciding = false;
        match refusal.kind {
            Some(ErrorKind::TransitionRefused | ErrorKind::NotFound | ErrorKind::Unauthorized) => {
                request.closed = true;
                request.note = Some(copy::REQUEST_GONE.to_owned());
            }
            Some(ErrorKind::ForbiddenRole) => {
                request.closed = true;
                request.note = Some(refusal.message);
            }
            // The engine's words say what is wrong with the code and how many tries are left. The
            // request stays: the engine closes it, with `pair.result`, when it denies it.
            Some(ErrorKind::PairingCodeInvalid) => request.note = Some(refusal.message),
            _ => request.note = Some(refusal.message),
        }
    }
}
