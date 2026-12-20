//! `pane.view.bind`: a harness that runs in a terminal pane tells the engine which session it is
//! (contract 28, section 3).
//!
//! Soyeht chooses the session id of a harness it can ask for one. Every other harness (one that
//! names its own session, one the person started in a shell, a session the person cleared or
//! resumed) says it from a hook: the connection is the pane's own, by the binding its process
//! carries (ADR 0165), so a process of another pane cannot speak for this one. The engine keeps
//! what it was told in memory, for as long as the pane runs the process that told it; the harness
//! tells again at its next hook, and nothing is guessed in between.
//!
//! The record is the file the harness names by the session id, found as ever by the exact name
//! (`soyeht-transcript`). The path the harness reports is never read: when the engine finds the
//! record, it only checks that it is the same file, and the view is `unreadable` when it is not.

use super::Binding;
use crate::{
    core::Core,
    errors::{self, Result},
    model,
};
use serde_json::Value;
use soyeht_platform::fs::canonicalize;
use soyeht_protocol::{
    PaneViewBindParams, PaneViewBindResult, PaneViewChangedEvent, RenderedViewState, event,
};
use soyeht_transcript::{Harness, is_session_id};
use std::{
    io,
    path::{Path, PathBuf},
};

/// What a pane's harness said of its session, and the process that said it.
pub(super) struct Bound {
    harness: &'static Harness,
    session: String,
    reported: Option<PathBuf>,
    instance_key: String,
    generation: u32,
}

impl Bound {
    fn same(&self, other: &Self) -> bool {
        self.harness.id == other.harness.id
            && self.session == other.session
            && self.reported == other.reported
            && self.instance_key == other.instance_key
            && self.generation == other.generation
    }
}

/// `pane.view.bind`.
pub(crate) fn bind(core: &mut Core, connection: &str, params: &Value) -> Result<Value> {
    let told: PaneViewBindParams = model::typed_params(params)?;
    let terminal = core
        .clients
        .get(connection)
        .and_then(|client| client.terminal_instance.clone())
        .ok_or_else(|| {
            errors::forbidden_role("Only the harness of a terminal pane tells its session")
        })?;
    let harness = soyeht_transcript::harness(&told.harness)
        .ok_or_else(|| errors::invalid("No rendered view for this harness"))?;
    if !is_session_id(&told.session_id) {
        return Err(errors::invalid("sessionId is not a session id"));
    }
    let reported = told
        .transcript_path
        .as_deref()
        .map(|path| {
            let path = PathBuf::from(path);
            path.is_absolute()
                .then_some(path)
                .ok_or_else(|| errors::invalid("transcriptPath must be absolute"))
        })
        .transpose()?;
    let bound = Bound {
        harness,
        session: told.session_id,
        reported,
        instance_key: terminal.instance_key,
        generation: terminal.generation,
    };
    let service = core.rendered_views_mut();
    let changed = service
        .bound
        .get(&terminal.pane_id)
        .is_none_or(|held| !held.same(&bound));
    if changed {
        service.bound.insert(terminal.pane_id.clone(), bound);
        // What was read for the old session is not this pane's any more; a client that reads
        // takes the new one up.
        service.entries.remove(&terminal.pane_id);
        let changed = PaneViewChangedEvent {
            pane_id: terminal.pane_id.clone(),
            state: RenderedViewState::Pending,
            last_seq: "0".into(),
        };
        core.transient_event(event::PANE_VIEW_CHANGED, model::to_value(&changed)?)?;
    }
    model::to_value(&PaneViewBindResult {
        pane_id: terminal.pane_id,
        harness: harness.id.to_owned(),
    })
}

/// What `pane_id`'s harness told the engine, while the pane runs the process that told it.
pub(super) fn told(core: &Core, pane_id: &str) -> Option<Binding> {
    let bound = core.rendered_views().bound.get(pane_id)?;
    current(core, pane_id, bound).then(|| Binding {
        harness: bound.harness,
        session: bound.session.clone(),
        reported: bound.reported.clone(),
    })
}

/// Lets go of what the panes that closed, or that run another process now, were told.
pub(super) fn forget_stale(core: &mut Core) {
    let stale: Vec<String> = core
        .rendered_views()
        .bound
        .iter()
        .filter(|(pane, bound)| !current(core, pane, bound))
        .map(|(pane, _)| pane.clone())
        .collect();
    for pane in stale {
        core.rendered_views_mut().bound.remove(&pane);
    }
}

fn current(core: &Core, pane_id: &str, bound: &Bound) -> bool {
    core.panes.get(pane_id).is_some_and(|running| {
        let pane = &running.stored;
        !pane.closed
            && pane.instance_key == bound.instance_key
            && pane.pane.generation == bound.generation
    })
}

/// Whether the path the harness reported is not the record the engine found by the session's name.
/// Nothing to say while either is not known (the record may not be written yet).
pub(super) fn disagreement(reported: Option<&Path>, found: Option<&Path>) -> Option<io::Error> {
    let (Some(reported), Some(found)) = (reported, found) else {
        return None;
    };
    let same = canonicalize(reported).is_ok_and(|reported| reported == found);
    (!same).then(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "The record the harness reported is not the one its session names",
        )
    })
}
