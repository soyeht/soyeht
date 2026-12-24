//! One log line for each stage of a harness switch, with how long it took. A switch can wait for
//! the start of the new agent, for its session or for its first words, and only these lines tell
//! which. They carry names of stages, kinds and durations, nothing the person or the agent wrote.

use super::CandidatePhase;
use crate::errors::Error;
use soyeht_platform::log::{Failure as _, Line};
use std::time::Instant;

/// What a switch has reached.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stage {
    /// The new agent's process exists. Before it: the end of the turn that ran, and the check or
    /// the install of the adapter.
    CandidateStarted,
    /// `initialize` was answered.
    Initialized,
    /// `authenticate` was answered, for a harness that asks for it.
    Authenticated,
    /// `session/new` was answered. A switch never loads a session.
    SessionCreated,
    /// The continuation package was written to the new agent. Before it: the model, the effort
    /// and the mode, each a request of its own.
    PackageSent,
    /// The new agent took the package, or there was none: the switch commits.
    Accepted,
}

impl Stage {
    fn name(self) -> &'static str {
        match self {
            Self::CandidateStarted => "candidate_started",
            Self::Initialized => "initialized",
            Self::Authenticated => "authenticated",
            Self::SessionCreated => "session_created",
            Self::PackageSent => "package_sent",
            Self::Accepted => "accepted",
        }
    }
}

impl CandidatePhase {
    /// The stage reached when the answer this phase waits for has come. The answers to the options
    /// are part of the time until the package is sent, which has its own line.
    pub(super) fn answered(&self) -> Option<Stage> {
        match self {
            Self::Initializing => Some(Stage::Initialized),
            Self::Authenticating => Some(Stage::Authenticated),
            Self::Opening => Some(Stage::SessionCreated),
            Self::Configuring { .. } | Self::Continuing(_) => None,
        }
    }
}

/// The clock of one switch: when it began, and when it reached its last stage. It begins once the
/// program of the new harness was found and read, which happens before the request takes the pane.
pub(super) struct Stages {
    began: Instant,
    last: Instant,
}

impl Stages {
    pub(super) fn start(now: Instant) -> Self {
        Self {
            began: now,
            last: now,
        }
    }

    /// Logs that the switch has reached `stage`.
    pub(super) fn reached(&mut self, stage: Stage) {
        self.line("engine.harness_switch_stage", Instant::now())
            .field("stage", stage.name())
            .emit();
    }

    /// Logs that the switch ended in `error`.
    pub(super) fn failed(&mut self, error: &Error) {
        self.line("engine.harness_switch_failed", Instant::now())
            .field("kind", error.failure_kind())
            .emit();
    }

    /// A line with the time since the stage before (`durationMs`) and since the start (`totalMs`).
    fn line(&mut self, name: &str, now: Instant) -> Line {
        let line = Line::new(name)
            .field("durationMs", (now - self.last).as_millis())
            .field("totalMs", (now - self.began).as_millis());
        self.last = now;
        line
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn each_line_has_the_time_of_its_stage_and_of_the_switch() {
        let began = Instant::now();
        let mut stages = Stages::start(began);
        let first = stages.line("stage", began + Duration::from_millis(300));
        assert_eq!(
            first.json(),
            r#"{"event":"stage","durationMs":"300","totalMs":"300"}"#
        );
        let second = stages.line("stage", began + Duration::from_millis(1_000));
        assert_eq!(
            second.json(),
            r#"{"event":"stage","durationMs":"700","totalMs":"1000"}"#
        );
    }
}
