//! Where a pane's conversation is read from: a record file the harness writes, or a server the
//! harness keeps it in, which is listed by running the harness's own program (contract 28,
//! section 3).

use super::poll_ms;
use crate::{agents::environment::launch_search_path, core::Core, streak::Streak};
use soyeht_protocol::{
    PaneState,
    limits::{RENDERED_VIEW_IDLE_POLL_MS, RENDERED_VIEW_WATCH_SEC},
};
use soyeht_ptyd::inherited_environment;
use soyeht_transcript::{Harness, Served};
use std::{collections::BTreeMap, ffi::OsString, path::PathBuf};

/// What a pane's rendered view reads its conversation from.
#[derive(Clone)]
pub(super) enum Record {
    /// A line file the harness writes, found by the session's name.
    File(&'static Harness),
    /// The harness keeps the conversation in its server. It is listed by running `program`, the
    /// very program Soyeht launched in the pane, never a name looked up on the search path.
    Served {
        harness: &'static Served,
        program: PathBuf,
    },
}

impl Record {
    /// The record of the harness `id` that Soyeht launched with `argv`, when the engine can read
    /// it.
    pub(super) fn of(id: &str, argv: &[String]) -> Option<Self> {
        if let Some(harness) = soyeht_transcript::harness(id) {
            return Some(Self::File(harness));
        }
        let harness = soyeht_transcript::served(id)?;
        let program = PathBuf::from(argv.first()?);
        program
            .is_absolute()
            .then_some(Self::Served { harness, program })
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
                Self::Served { harness, program },
                Self::Served {
                    harness: other,
                    program: other_program,
                },
            ) => harness.id == other.id && program == other_program,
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

/// What the program that lists a conversation starts with: the names a pane's process gets and
/// nothing else, so that it reaches the same server as the pane's harness. The search path is the
/// person's login shell's, which a program that is a script finds its interpreter on. It asks the
/// shell when no answer is known yet, so it never runs under the Core lock.
pub(super) fn environment() -> BTreeMap<OsString, OsString> {
    let mut environment: BTreeMap<OsString, OsString> = inherited_environment()
        .map(|(name, value)| (name.into(), value))
        .collect();
    environment.insert("PATH".into(), launch_search_path());
    environment
}
