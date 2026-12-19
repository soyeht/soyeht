//! The target's part of a native move (contract 26, section 6.2): whether the artifact can be
//! placed here, and the placing, which runs off the Core lock when `move.start` asks for it.
//!
//! What the target places is decided by the target: its own declaration for the harness, its own
//! knowledge of the harness's version, and the checks of `archive::place`. The manifest and the
//! source are not believed.

use super::{Layout, layout_of, place};
use crate::{core::Core, errors::Result, moves::stage};
use soyeht_protocol::{MoveArtifact, MoveArtifactKind, MoveManifest};
use std::path::PathBuf;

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
}

/// The version the harness reported the last time this machine started it, which is the one the
/// harness that loads the session has.
fn reported_version(core: &Core, harness: &str) -> Option<String> {
    core.agents
        .values()
        .filter(|agent| agent.state.launch.id == harness)
        .filter_map(|agent| {
            let initialized = agent.state.initialized.as_ref()?;
            Some((agent.state.last_update_ms, initialized.version.clone()))
        })
        .max_by_key(|(at, _)| *at)
        .map(|(_, version)| version)
}

/// Decides, under the lock and without reading a file, whether the native artifact of `manifest`
/// is placed. It is not when this machine has no declaration for the harness, when the harness
/// here is not one whose version the declaration accepts for the source's, or when the
/// declaration cannot carry a session at all.
pub(crate) fn plan(core: &Core, move_id: &str, manifest: &MoveManifest, cwd: &str) -> Plan {
    let Some(artifact) = manifest
        .artifacts
        .iter()
        .find(|artifact| artifact.kind == MoveArtifactKind::Native)
    else {
        return Plan::Package("native_unsupported");
    };
    let Some(layout) = layout_of(core.hooks.as_ref(), &manifest.pane.harness) else {
        return Plan::Package("native_unsupported");
    };
    let here = reported_version(core, &manifest.pane.harness);
    let accepted = match (manifest.harness_version.as_deref(), here.as_deref()) {
        (Some(source), Some(target)) => (layout.accepts)(source, target),
        _ => false,
    };
    if !accepted || !layout.can_carry() {
        return Plan::Package("native_version");
    }
    Plan::Place(Box::new(Job {
        layout,
        move_id: move_id.to_owned(),
        folder: crate::moves::artifacts::directory(&core.directory, move_id),
        artifact: artifact.clone(),
        cwd: cwd.to_owned(),
    }))
}

/// A placed session: its id, and the layout it was placed by.
pub(crate) struct Placed {
    pub(crate) session: String,
    pub(crate) layout: Layout,
}

impl Job {
    /// Reads the artifact from the parts the target holds and places the session. The reason of
    /// the package, by what refused it, when it is not placed.
    pub(crate) fn run(self) -> Result<std::result::Result<Placed, &'static str>> {
        let whole = stage::read_whole(&self.folder, &self.artifact)?;
        Ok(
            match place(&self.layout, &self.move_id, &whole, &self.cwd) {
                Ok(session) => Ok(Placed {
                    session,
                    layout: self.layout,
                }),
                Err(refused) => {
                    soyeht_platform::log::event(
                        "engine.move_native_refused",
                        &[("kind", refused.kind())],
                    );
                    Err("native_refused")
                }
            },
        )
    }
}
