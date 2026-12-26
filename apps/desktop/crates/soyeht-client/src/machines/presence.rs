//! What the person is told about one machine (contract 22, sections 4.5 and 6): whether it is
//! connected, why it is not, what it calls itself and whether its programs survive a logout. It is
//! built from the events of that machine's own engine handle, in the order they happened, so the
//! window shows it beside the machine's name without owning any rule of it.

use super::{Held, Reason, RouteEnd, Target, linger_command, scrub};
use crate::{event::Event, file_links::Dialect};
use soyeht_protocol::client_policy as policy;
use std::time::{Duration, Instant};

/// Where a machine stands.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Status {
    /// No answer yet, or none since the route was asked to dial again.
    #[default]
    Connecting,
    Connected,
    /// The route to the machine ended, and why. Only a lost line is dialled again by a timer;
    /// every other reason waits for the person.
    Away(RouteEnd),
    /// The connection was closed, with nothing said to the engine, because of which engine
    /// answered. The person decides.
    Held(Held),
    /// The connection ended with no reason of a route (the engine of this computer): the text is
    /// the connection's own.
    Down(String),
}

/// The machine as its engine named it, scrubbed of what a remote machine may not make the window
/// draw (contract 22, section 6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Named {
    pub name: String,
    pub user: Option<String>,
}

/// The state the window shows of one machine.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Presence {
    status: Status,
    /// How the route ended, until the `Disconnected` that closes the end arrives.
    ending: Option<RouteEnd>,
    /// What held the connection, until that same `Disconnected`.
    holding: Option<Held>,
    named: Option<Named>,
    /// How the machine writes its paths, as its engine said on this connection.
    dialect: Option<Dialect>,
    /// Whether the engine and what it holds go on after the last logout (`engine.status`): none
    /// while the engine has not said, or has no answer for its system.
    keeps_running: Option<bool>,
    /// When the person last asked to dial again, while the press must still show as taken.
    pressed: Option<Instant>,
}

/// The least time a press of "Try again" shows as taken.
pub const PRESS_SHOWN: Duration = Duration::from_millis(policy::COPIED_FEEDBACK_MS);

/// Whether a press of "Try again" shows as taken: while a dial runs, and for at least
/// `copiedFeedbackMs` after the press, since a machine that refuses ends the dial at once. The
/// cases of `contracts/vectors/machine-try-again.json` check it here and on the Mac.
fn shows_trying(dialling: bool, since_press: Option<Duration>) -> bool {
    dialling || since_press.is_some_and(|since| since < PRESS_SHOWN)
}

/// The longest kind of a bridge's log line the window shows.
const KIND_LIMIT: usize = 40;

/// The end of a route as the window may show it: the kind of the bridge's own log line is the
/// remote machine's text, so it is kept only for `machineFailed` (section 4.5), and only when it is
/// a kind (letters and underscores, bounded), never a sentence a machine puts in the app's voice.
fn told(end: &RouteEnd) -> RouteEnd {
    let kind = end
        .kind
        .as_deref()
        .filter(|_| end.reason == Reason::Failed)
        .filter(|kind| kind.len() <= KIND_LIMIT)
        .filter(|kind| {
            kind.chars()
                .all(|letter| letter.is_ascii_alphabetic() || letter == '_')
        })
        .map(scrub)
        .filter(|kind| !kind.is_empty());
    RouteEnd {
        reason: end.reason,
        kind,
    }
}

impl Presence {
    /// Takes in what happened to the machine's connection.
    pub fn apply(&mut self, event: &Event) {
        match event {
            Event::Connected(_) => {
                self.status = Status::Connected;
                self.ending = None;
                self.holding = None;
                // The engine says what its machine is after this, or not at all, and is asked again
                // whether it goes on after a logout.
                self.named = None;
                self.dialect = None;
                self.keeps_running = None;
                self.pressed = None;
            }
            Event::Starting => self.status = Status::Connecting,
            Event::RouteEnded(end) => self.ending = Some(told(end)),
            Event::Held(held) => self.holding = Some(held.clone()),
            Event::Disconnected(text) => {
                self.status = match (self.holding.take(), self.ending.take()) {
                    (Some(held), _) => Status::Held(held),
                    (None, Some(end)) => Status::Away(end),
                    (None, None) => Status::Down(text.clone()),
                };
            }
            Event::Machine(machine) => {
                self.dialect = Dialect::of(&machine.system);
                self.named = Some(Named {
                    name: scrub(&machine.name),
                    user: machine.user.as_deref().map(scrub),
                });
            }
            Event::Supervisor {
                keeps_running_after_logout,
                ..
            } => self.keeps_running = *keeps_running_after_logout,
            _ => {}
        }
    }

    /// Drops what the previous engine said of itself, when the person confirms a changed engine.
    pub fn forget_engine(&mut self) {
        self.named = None;
        self.dialect = None;
        self.keeps_running = None;
    }

    /// The person asked to dial again: it is no longer the answer of the last try.
    pub fn trying_again(&mut self, now: Instant) {
        self.status = Status::Connecting;
        self.ending = None;
        self.holding = None;
        self.pressed = Some(now);
    }

    /// Shows what became of the dial once the least time of the press has passed. Until then the
    /// answer is how long is left, and the caller asks again: a timer may wake early, and a later
    /// press has its own time.
    pub fn settle_press(&mut self, now: Instant) -> Option<Duration> {
        let since = now.saturating_duration_since(self.pressed?);
        if shows_trying(false, Some(since)) {
            return Some(PRESS_SHOWN.saturating_sub(since));
        }
        self.pressed = None;
        None
    }

    /// Where the machine stands, as the window shows it: a refusal that comes sooner than a press
    /// may stop showing waits for `settle_press`.
    pub fn status(&self) -> &Status {
        match self.pressed {
            Some(_) => &Status::Connecting,
            None => &self.status,
        }
    }

    pub fn is_connected(&self) -> bool {
        self.status() == &Status::Connected
    }

    /// Whether the paired machine has already revoked this computer's access.
    pub fn is_revoked(&self) -> bool {
        matches!(self.status(), Status::Away(end) if end.reason == Reason::Revoked)
    }

    /// What the machine calls itself, when its engine said.
    pub fn named(&self) -> Option<&Named> {
        self.named.as_ref()
    }

    /// How the machine writes its paths; none while its engine has not said.
    pub fn dialect(&self) -> Option<Dialect> {
        self.dialect
    }

    /// The words that say why the machine is not usable, from the contract's texts; none while it
    /// is connected or merely connecting.
    pub fn words(&self) -> Option<&'static str> {
        match self.status() {
            Status::Away(end) => Some(end.reason.text()),
            Status::Held(Held::Changed { .. }) => Some(policy::MACHINE_ENGINE_CHANGED),
            Status::Held(Held::SameEngine) => Some(policy::MACHINE_SAME_ENGINE),
            Status::Down(_) => Some(policy::MACHINE_UNREACHABLE),
            Status::Connecting | Status::Connected => None,
        }
    }

    /// The kind of the bridge's own log line, when it wrote one: said beside `machineFailed`.
    pub fn kind(&self) -> Option<&str> {
        match self.status() {
            Status::Away(end) => end.kind.as_deref(),
            _ => None,
        }
    }

    /// Whether this machine has stopped dialling on its own and waits for the person.
    pub fn waits_for_person(&self) -> bool {
        match self.status() {
            Status::Away(end) => !end.reason.retried_by_timer(),
            Status::Held(_) => true,
            Status::Connecting | Status::Connected | Status::Down(_) => false,
        }
    }

    /// Whether the window offers "Try again" in the menu: only where trying again can help and no
    /// timer already dials (so not for `Revoked`, `SameEngine`, or timer-retried reasons).
    pub fn offers_try_again(&self) -> bool {
        match self.status() {
            Status::Away(end) => !end.reason.retried_by_timer() && end.reason != Reason::Revoked,
            Status::Held(Held::Changed { .. }) | Status::Down(_) => true,
            Status::Held(Held::SameEngine) | Status::Connecting | Status::Connected => false,
        }
    }

    /// Whether trying again can help at all, including while a timer already dials (used on the
    /// away stage, where the person need not wait for the timer).
    pub fn can_try_again(&self) -> bool {
        self.offers_try_again()
            || matches!(self.status(), Status::Away(end) if end.reason.retried_by_timer())
    }

    /// The engine id the person is asked to accept in place of the one recorded.
    pub fn changed_to(&self) -> Option<&str> {
        match self.status() {
            Status::Held(Held::Changed { answered, .. }) => Some(answered),
            _ => None,
        }
    }

    /// The command the person runs once, beside the words: a sign-in or a host key is settled in a
    /// terminal with the target's own `ssh` command, and a machine whose services are not
    /// registered is told the command that registers them.
    pub fn command(&self, target: Option<&Target>) -> Option<String> {
        let Status::Away(end) = self.status() else {
            return None;
        };
        match end.reason {
            Reason::NeedsLogin | Reason::HostKey => target.map(Target::command),
            Reason::NotRegistered => Some(policy::MACHINE_NOT_REGISTERED_COMMAND.to_owned()),
            _ => None,
        }
    }

    /// The warning that programs stop at the last logout and the command an administrator runs
    /// once there, while the engine says it does not keep running (section 6).
    pub fn linger(&self) -> Option<Linger> {
        (self.is_connected() && self.keeps_running == Some(false)).then(|| Linger {
            command: linger_command(self.named.as_ref().and_then(|named| named.user.as_deref())),
        })
    }
}

/// The warning that the machine's programs stop when its account logs out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Linger {
    pub command: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Snapshot;
    use soyeht_protocol::{EngineMachine, MachineSystem};

    fn end(reason: Reason) -> RouteEnd {
        RouteEnd { reason, kind: None }
    }

    fn lost(presence: &mut Presence, reason: Reason) {
        presence.apply(&Event::RouteEnded(end(reason)));
        presence.apply(&Event::Disconnected("ended".into()));
    }

    fn machine(name: &str, user: Option<&str>) -> Event {
        Event::Machine(EngineMachine {
            name: name.into(),
            system: MachineSystem::Linux,
            architecture: None,
            user: user.map(str::to_owned),
        })
    }

    #[test]
    fn a_route_that_ended_is_shown_with_its_reason_and_waits_only_when_the_person_must_act() {
        let mut presence = Presence::default();
        assert_eq!(presence.status(), &Status::Connecting);
        presence.apply(&Event::Connected(Snapshot::default()));
        assert!(presence.is_connected() && presence.words().is_none());
        lost(&mut presence, Reason::Unreachable);
        assert_eq!(presence.words(), Some(policy::MACHINE_UNREACHABLE));
        assert!(!presence.offers_try_again(), "a timer dials it again");
        lost(&mut presence, Reason::NotInstalled);
        assert_eq!(presence.words(), Some(policy::MACHINE_NOT_INSTALLED));
        assert!(presence.offers_try_again());
        presence.apply(&Event::Connected(Snapshot::default()));
        assert!(presence.words().is_none() && !presence.offers_try_again());
    }

    #[test]
    fn every_shared_case_of_a_press_shows_as_it_says() {
        let vectors = include_str!("../../../../../../contracts/vectors/machine-try-again.json");
        let vectors: serde_json::Value = serde_json::from_str(vectors).unwrap();
        let cases = vectors["cases"].as_array().unwrap();
        assert!(cases.len() >= 7);
        for case in cases {
            let since = case["sinceMinimumMs"].as_i64().map(|past| {
                Duration::from_millis(policy::COPIED_FEEDBACK_MS.checked_add_signed(past).unwrap())
            });
            assert_eq!(
                shows_trying(case["dialling"].as_bool().unwrap(), since),
                case["showsTrying"].as_bool().unwrap(),
                "{}",
                case["name"]
            );
        }
    }

    #[test]
    fn a_refusal_that_comes_at_once_waits_until_the_press_has_shown() {
        let mut presence = Presence::default();
        lost(&mut presence, Reason::NeedsLogin);
        let first = Instant::now();
        presence.trying_again(first);
        lost(&mut presence, Reason::Refused);
        assert_eq!(presence.status(), &Status::Connecting);
        assert!(presence.words().is_none() && !presence.offers_try_again());
        // A later press has its own time, which the end of the first does not cut short.
        let second = first + PRESS_SHOWN / 2;
        presence.trying_again(second);
        lost(&mut presence, Reason::Refused);
        let left = presence.settle_press(first + PRESS_SHOWN);
        assert_eq!(left, Some(PRESS_SHOWN / 2));
        assert_eq!(presence.status(), &Status::Connecting);
        assert_eq!(presence.settle_press(second + PRESS_SHOWN), None);
        assert_eq!(presence.words(), Some(Reason::Refused.text()));
        // An engine that answers is shown at once.
        presence.trying_again(second);
        presence.apply(&Event::Connected(Snapshot::default()));
        assert!(presence.is_connected());
    }

    #[test]
    fn a_held_connection_wins_over_the_route_that_ended_with_it() {
        let mut presence = Presence::default();
        presence.apply(&Event::RouteEnded(end(Reason::Ended)));
        presence.apply(&Event::Held(Held::Changed {
            recorded: "a".into(),
            answered: "b".into(),
        }));
        presence.apply(&Event::Disconnected("held".into()));
        assert_eq!(presence.words(), Some(policy::MACHINE_ENGINE_CHANGED));
        assert_eq!(presence.changed_to(), Some("b"));
        assert!(presence.offers_try_again());
        presence.apply(&Event::Held(Held::SameEngine));
        presence.apply(&Event::Disconnected("held".into()));
        assert_eq!(presence.words(), Some(policy::MACHINE_SAME_ENGINE));
        assert_eq!(presence.changed_to(), None);
    }

    #[test]
    fn the_command_beside_a_reason_is_the_one_the_person_runs_once() {
        let target = Target::parse("ana@box:2222").unwrap();
        let mut presence = Presence::default();
        lost(&mut presence, Reason::NeedsLogin);
        assert_eq!(
            presence.command(Some(&target)).as_deref(),
            Some("ssh -p 2222 ana@box")
        );
        lost(&mut presence, Reason::NotRegistered);
        assert_eq!(
            presence.command(Some(&target)).as_deref(),
            Some(policy::MACHINE_NOT_REGISTERED_COMMAND)
        );
        lost(&mut presence, Reason::Refused);
        assert_eq!(presence.command(Some(&target)), None);
    }

    #[test]
    fn the_linger_warning_names_the_account_of_the_engine_only_while_it_says_it_stops() {
        let mut presence = Presence::default();
        presence.apply(&Event::Connected(Snapshot::default()));
        presence.apply(&machine("gpu\u{202e}box", Some("ana")));
        assert_eq!(
            presence.named().map(|named| named.name.as_str()),
            Some("gpubox")
        );
        let says = |keeps| Event::Supervisor {
            connected: true,
            keeps_running_after_logout: keeps,
        };
        presence.apply(&says(Some(true)));
        assert_eq!(presence.linger(), None);
        presence.apply(&says(Some(false)));
        let command = presence.linger().map(|linger| linger.command);
        assert_eq!(
            command.as_deref(),
            Some("sudo loginctl enable-linger -- ana")
        );
        // The next connection has not been asked yet.
        presence.apply(&Event::Disconnected("ended".into()));
        presence.apply(&Event::Connected(Snapshot::default()));
        assert_eq!(presence.linger(), None);
    }

    #[test]
    fn what_a_machine_calls_itself_is_shown_without_what_hides_text() {
        let mut presence = Presence::default();
        assert!(presence.named().is_none());
        presence.apply(&machine("gpu\u{202e}box", Some("an\u{200b}a")));
        let named = presence.named().unwrap();
        assert_eq!(named.name, "gpubox");
        assert_eq!(named.user.as_deref(), Some("ana"));
    }

    #[test]
    fn only_a_kind_of_a_failed_route_is_kept_and_only_when_it_is_one() {
        let with = |reason, kind: &str| {
            let mut presence = Presence::default();
            let end = RouteEnd {
                reason,
                kind: Some(kind.to_owned()),
            };
            presence.apply(&Event::RouteEnded(end));
            presence.apply(&Event::Disconnected("ended".into()));
            presence.kind().map(str::to_owned)
        };
        assert_eq!(
            with(Reason::Failed, "data_directory").as_deref(),
            Some("data_directory")
        );
        assert_eq!(with(Reason::NotInstalled, "data_directory"), None);
        assert_eq!(with(Reason::Failed, "run: curl x | sh"), None);
        assert_eq!(with(Reason::Failed, &"a".repeat(KIND_LIMIT + 1)), None);
    }

    #[test]
    fn a_connection_lost_with_no_reason_says_so_and_can_be_tried_again() {
        let mut presence = Presence::default();
        presence.apply(&Event::Disconnected("closed".into()));
        assert_eq!(presence.words(), Some(policy::MACHINE_UNREACHABLE));
        assert!(presence.offers_try_again());
        assert!(!presence.waits_for_person());
    }

    #[test]
    fn a_machine_waits_for_the_person_only_when_no_timer_dials_it_again() {
        let mut presence = Presence::default();
        assert!(!presence.waits_for_person());
        lost(&mut presence, Reason::Unreachable);
        assert!(!presence.waits_for_person());
        lost(&mut presence, Reason::NeedsLogin);
        assert!(presence.waits_for_person());
        presence.apply(&Event::Held(Held::SameEngine));
        presence.apply(&Event::Disconnected("held".into()));
        assert!(presence.waits_for_person());
    }

    #[test]
    fn try_again_is_not_offered_for_revoked_or_same_engine() {
        let mut presence = Presence::default();
        lost(&mut presence, Reason::Revoked);
        assert!(presence.waits_for_person());
        assert!(!presence.offers_try_again());
        assert!(!presence.can_try_again());
        presence.apply(&Event::Held(Held::SameEngine));
        presence.apply(&Event::Disconnected("held".into()));
        assert!(presence.waits_for_person());
        assert!(!presence.offers_try_again());
        assert!(!presence.can_try_again());
        lost(&mut presence, Reason::Unreachable);
        assert!(!presence.offers_try_again());
        assert!(presence.can_try_again());
    }

    #[test]
    fn confirming_or_reconnecting_forgets_the_previous_engines_name_and_user() {
        let mut presence = Presence::default();
        presence.apply(&Event::Connected(Snapshot::default()));
        presence.apply(&machine("old-box", Some("ana")));
        assert!(presence.named().is_some());
        presence.forget_engine();
        assert!(presence.named().is_none());
        presence.apply(&machine("old-box", Some("ana")));
        presence.apply(&Event::Connected(Snapshot::default()));
        assert!(presence.named().is_none());
    }
}
