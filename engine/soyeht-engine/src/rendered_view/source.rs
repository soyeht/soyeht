//! Where a pane's conversation is read from: a record file the harness writes, or a server the
//! harness keeps it in, which is listed by running the harness's own program (contract 28,
//! section 3).

use super::poll_ms;
use crate::{
    agents::environment::launch_search_path, core::Core, streak::Streak, tick_due::within_ms,
};
use soyeht_protocol::{
    PaneState,
    limits::{RENDERED_VIEW_IDLE_POLL_MS, RENDERED_VIEW_SERVED_IDLE_MS, RENDERED_VIEW_WATCH_SEC},
};
use soyeht_ptyd::terminal_environment;
use soyeht_transcript::{Harness, Served};
use std::{collections::BTreeMap, ffi::OsString, path::PathBuf};

/// What a pane's rendered view reads its conversation from.
#[derive(Clone)]
pub(super) enum Record {
    /// A line file the harness writes, found by the session's name.
    File(&'static Harness),
    /// The harness keeps the conversation in its server. It is listed by running `program`, the
    /// very program Soyeht launched in the pane, never a name looked up on the search path, in
    /// the `folder` the pane's harness was started in.
    Served {
        harness: &'static Served,
        program: PathBuf,
        folder: PathBuf,
    },
}

/// What the last step of a record was taken after: how much of the pane's output the engine had
/// then, and when it was.
#[derive(Clone, Copy)]
pub(super) struct Looked {
    pub(super) output: u64,
    pub(super) at_ms: i64,
}

impl Record {
    /// The record of the harness `id` that Soyeht launched with `argv` in `folder`, when the
    /// engine can read it.
    pub(super) fn of(id: &str, argv: &[String], folder: &str) -> Option<Self> {
        if let Some(harness) = soyeht_transcript::harness(id) {
            return Some(Self::File(harness));
        }
        let harness = soyeht_transcript::served(id)?;
        let program = PathBuf::from(argv.first()?);
        program.is_absolute().then(|| Self::Served {
            harness,
            program,
            folder: folder.into(),
        })
    }

    /// The registry id of the harness.
    pub(super) fn id(&self) -> &'static str {
        match self {
            Self::File(harness) => harness.id,
            Self::Served { harness, .. } => harness.id,
        }
    }

    pub(super) fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::File(one), Self::File(other)) => one.id == other.id,
            (
                Self::Served {
                    harness,
                    program,
                    folder,
                },
                Self::Served {
                    harness: other,
                    program: other_program,
                    folder: other_folder,
                },
            ) => harness.id == other.id && program == other_program && folder == other_folder,
            _ => false,
        }
    }

    /// Whether the conversation of the pane may be looked at now. A file is there to read whatever
    /// runs. Listing a server runs the harness's program, which talks to the person's background
    /// service and starts it when it is not running, so it runs only while the pane's process
    /// does, which the engine knows only with its supervisor.
    pub(super) fn readable(&self, core: &Core, pane_id: &str) -> bool {
        match self {
            Self::File(_) => true,
            Self::Served { .. } => {
                core.ptyd.is_some()
                    && core.panes.get(pane_id).is_some_and(|pane| {
                        !pane.stored.closed
                            && pane.stored.instance_id.is_some()
                            && pane.stored.pane.state != PaneState::Dead
                    })
            }
        }
    }

    /// The time between two looks at a conversation that gave nothing new `quiet` times in a row
    /// ([`poll_ms`]). A look at a served one is a process, so it starts one step further apart.
    pub(super) fn interval_ms(&self, quiet: u32) -> i64 {
        match self {
            Self::File(_) => poll_ms(quiet),
            Self::Served { .. } => poll_ms(quiet.saturating_add(1)),
        }
    }

    /// The longest pause between two steps of this record.
    fn max_wait_ms(&self) -> i64 {
        match self {
            Self::File(_) => RENDERED_VIEW_IDLE_POLL_MS as i64,
            Self::Served { .. } => {
                (RENDERED_VIEW_SERVED_IDLE_MS as i64).max((RENDERED_VIEW_WATCH_SEC as i64) * 1000)
            }
        }
    }

    /// The earliest time the next step is worth taking: `next_step_ms`, except for a served
    /// conversation of a pane that has written nothing since it was last listed. A deadline
    /// further away than the longest pause (the clock went back) is due now.
    pub(super) fn due_ms(
        &self,
        next_step_ms: i64,
        looked: Option<Looked>,
        output: u64,
        now: i64,
    ) -> i64 {
        let at = match (self, looked) {
            (Self::Served { .. }, Some(looked)) if looked.output == output => next_step_ms.max(
                looked
                    .at_ms
                    .saturating_add(RENDERED_VIEW_SERVED_IDLE_MS as i64),
            ),
            _ => next_step_ms,
        };
        let max = self.max_wait_ms();
        if within_ms(now, at.saturating_sub(max), max) {
            at
        } else {
            now
        }
    }

    /// Whether a file record is due for a step at `now`.
    pub(super) fn file_due(&self, next_step_ms: i64, now: i64) -> bool {
        matches!(self, Self::File(_)) && now >= self.due_ms(next_step_ms, None, 0, now)
    }

    /// The streak of the failures to read it. A file is looked at again at the interval of its
    /// looks; a program that keeps failing is also run less and less often.
    pub(super) fn failures(&self) -> Streak {
        match self {
            Self::File(_) => Streak::once(),
            Self::Served { .. } => Streak::retrying(
                RENDERED_VIEW_IDLE_POLL_MS as i64,
                (RENDERED_VIEW_WATCH_SEC as i64) * 1000,
            ),
        }
    }
}

/// What the program that lists a conversation starts with: what a terminal is given, the login
/// session's variables included, so that it reaches the same server as the pane's harness and a
/// server it starts is like one the harness starts; and nothing else (not the variables of a pane's
/// launch configuration). The search path is the person's login shell's, which a program that is a
/// script finds its interpreter on. It can wait for that shell and for the user's service manager,
/// so it never runs under the Core lock.
pub(super) fn environment() -> BTreeMap<OsString, OsString> {
    let mut environment: BTreeMap<OsString, OsString> =
        terminal_environment().into_iter().collect();
    environment.insert("PATH".into(), launch_search_path());
    environment
}
