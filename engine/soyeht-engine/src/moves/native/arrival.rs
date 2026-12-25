//! The target's part of a native move (contract 26, section 6.2): whether the artifact can be
//! placed here, and the placing, which runs off the Core lock when `move.start` asks for it.
//!
//! What the target places is decided by the target: its own declaration for the harness, its own
//! knowledge of the harness's version, and the checks of `archive::place`. The manifest and the
//! source are not believed.

use super::{Layout, layout_of, place, reason};
use crate::{
    agents::registry,
    core::Core,
    errors::{self, Error, Result},
    moves::stage,
};
use soyeht_protocol::{ErrorKind, HarnessLaunch, MoveArtifact, MoveArtifactKind, MoveManifest};
use std::{cell::Cell, path::PathBuf};

/// What `move.start` does with the native artifact of a move.
pub(crate) enum Plan {
    Place(Box<Job>),
    /// The session is not placed, and the move continues from the package for this reason.
    Package(&'static str),
}

/// The placing, with what it needs, copied under the lock.
pub(crate) struct Job {
    layout: Layout,
    move_id: String,
    folder: PathBuf,
    artifact: MoveArtifact,
    cwd: String,
    /// What decides the version of the harness that loads the session (see [`Known`]).
    version: VersionCheck,
}

/// What the version of the harness here is decided from, off the lock: the program the harness
/// starts here now, and what the panes that already started it reported.
struct VersionCheck {
    directory: PathBuf,
    harness: String,
    source: Option<String>,
    known: Vec<Known>,
}

/// What a pane that started the harness here reported.
struct Known {
    launch: HarnessLaunch,
    digest: String,
    version: String,
    at: i64,
}

impl VersionCheck {
    fn of(core: &Core, harness: &str, source: Option<&str>) -> Self {
        let known = core
            .agents
            .values()
            .filter(|agent| agent.state.launch.id == harness)
            .filter_map(|agent| {
                Some(Known {
                    launch: agent.state.launch.clone(),
                    digest: agent.state.binary_digest.clone(),
                    version: agent.state.initialized.as_ref()?.version.clone(),
                    at: agent.state.last_update_ms,
                })
            })
            .collect();
        Self {
            directory: core.directory.clone(),
            harness: harness.to_owned(),
            source: source.map(str::to_owned),
            known,
        }
    }

    /// Whether the declaration accepts the version of the harness as it would start here now: the
    /// one a pane that started the very same program (the launch and the digest of its file, as
    /// `harness.list` tells builds apart) reported last. A version nobody here has reported is
    /// never accepted.
    fn accepted_by(&self, layout: &Layout) -> bool {
        let Some(source) = self.source.as_deref() else {
            return false;
        };
        let prepared = match registry::prepare(&self.directory, &self.harness) {
            Ok(prepared) => prepared,
            Err(error) => {
                // Whatever it was, the move goes on from the package.
                if is_a_failure(&error) {
                    soyeht_platform::log::failure("engine.move_harness_unread", &error);
                }
                return false;
            }
        };
        let (launch, digest) = prepared.into_parts();
        self.known
            .iter()
            .filter(|known| known.launch == launch && known.digest == digest)
            .max_by_key(|known| known.at)
            .is_some_and(|known| (layout.accepts)(source, &known.version))
    }
}

/// Whether a harness that could not be prepared here is worth a line in the log. A machine without
/// the harness is an ordinary one. So reads one whose program is there and may not be run any more:
/// as a shell does, the search passes over a file that is not executable.
pub(super) fn is_a_failure(error: &Error) -> bool {
    errors::kind(error) != ErrorKind::HarnessUnavailable
}

/// Decides, under the lock and without reading a file, whether the native artifact of `manifest`
/// is placed: it is not when the source sent none, or when this machine has no declaration for
/// the harness that can carry a session. The version of the harness here is read by the job, off
/// the lock, because it takes the digest of the program.
pub(crate) fn plan(core: &Core, move_id: &str, manifest: &MoveManifest, cwd: &str) -> Plan {
    let Some(artifact) = manifest
        .artifacts
        .iter()
        .find(|artifact| artifact.kind == MoveArtifactKind::Native)
    else {
        return Plan::Package(reason::UNSUPPORTED);
    };
    let layout = layout_of(core.hooks.as_ref(), &manifest.pane.harness).filter(Layout::can_carry);
    let Some(layout) = layout else {
        return Plan::Package(reason::UNSUPPORTED);
    };
    Plan::Place(Box::new(Job {
        layout,
        move_id: move_id.to_owned(),
        folder: crate::moves::artifacts::directory(&core.directory, move_id),
        artifact: artifact.clone(),
        cwd: cwd.to_owned(),
        version: VersionCheck::of(
            core,
            &manifest.pane.harness,
            manifest.harness_version.as_deref(),
        ),
    }))
}

/// A placed session: its id, and the layout it was placed by. The folder is the move's until the
/// agent that loads it is started: a `Placed` that is dropped before that (the start failed, or
/// the request ran out of time) takes the folder away, so a retry does not meet a session of its
/// own making. The drop does IO, so the Core lock never holds one that is armed: the request's last
/// step gives the removal to a background job (`release`) and the drop that follows does nothing.
/// An armed one is dropped only by the worker whose result came after its request ended.
pub(crate) struct Placed {
    pub(crate) session: String,
    layout: Layout,
    armed: Cell<bool>,
}

impl Placed {
    pub(super) fn new(session: String, layout: Layout) -> Self {
        Self {
            session,
            layout,
            armed: Cell::new(true),
        }
    }

    /// The agent that loads the session is started: the folder is the harness's now.
    pub(crate) fn keep(&self) {
        self.armed.set(false);
    }

    /// Takes the removal of the folder from the drop and gives the folder, when it was to be
    /// removed: the removal walks the folder, so a caller that holds the Core lock hands it to a
    /// background job.
    pub(crate) fn release(&self) -> Option<PathBuf> {
        self.armed
            .replace(false)
            .then(|| self.layout.folder_of(&self.session))
    }
}

impl Drop for Placed {
    fn drop(&mut self) {
        if self.armed.get() {
            super::remove(&self.layout.folder_of(&self.session));
        }
    }
}

impl Job {
    /// Reads the artifact from the parts the target holds and places the session. The reason of
    /// the package, by what refused it, when it is not placed.
    pub(crate) fn run(self) -> Result<std::result::Result<Placed, &'static str>> {
        if !self.version.accepted_by(&self.layout) {
            return Ok(Err(reason::VERSION));
        }
        let whole = stage::read_whole(&self.folder, &self.artifact)?;
        Ok(
            match place(&self.layout, &self.move_id, &whole, &self.cwd) {
                Ok(session) => Ok(Placed::new(session, self.layout)),
                Err(refused) => {
                    soyeht_platform::log::event(
                        "engine.move_native_refused",
                        &[("kind", refused.kind())],
                    );
                    Err(reason::REFUSED)
                }
            },
        )
    }
}
