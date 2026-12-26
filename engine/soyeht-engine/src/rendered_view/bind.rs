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

use super::{Binding, source::Record};
use crate::{
    core::Core,
    errors::{self, Result},
    model::{self, TerminalInstance},
    pane_binding::require_current,
};
use serde_json::Value;
use soyeht_platform::{
    fs::canonicalize,
    log::{self, Failure as _},
};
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
    terminal: TerminalInstance,
    /// The last runs of the hook heard from this process (`attemptId`), the newest last.
    attempts: Vec<String>,
}

/// The runs of a hook a pane remembers, so a second try of one says nothing however late.
const ATTEMPTS_HELD: usize = 4;

impl Bound {
    fn same(&self, other: &Self) -> bool {
        self.harness.id == other.harness.id
            && self.session == other.session
            && self.reported == other.reported
            && self.terminal == other.terminal
    }
}

/// The log event of a harness's report the engine did not take.
const BIND_REFUSED: &str = "engine.view_bind_refused";
/// The log event of the first report taken after a refused one.
const BIND_RECOVERED: &str = "engine.view_bind_recovered";

/// `pane.view.bind`. A harness's hook is the only caller and shows its person nothing of a
/// refusal, so the engine's log is where a binding that never takes can be found.
pub(crate) fn bind(core: &mut Core, connection: &str, params: &Value) -> Result<Value> {
    let pane = core
        .clients
        .get(connection)
        .and_then(|client| client.terminal_instance.as_ref())
        .map(|terminal| terminal.pane_id.clone())
        .unwrap_or_default();
    let answer = take(core, connection, params);
    let service = core.rendered_views_mut();
    match &answer {
        Err(error) => {
            let kind = error.failure_kind();
            if service.refused.get(&pane) != Some(&kind) {
                log::failure(BIND_REFUSED, error);
                service.refused.insert(pane, kind);
            }
        }
        Ok(_) => {
            if service.refused.remove(&pane).is_some() {
                log::event(BIND_RECOVERED, &[]);
            }
        }
    }
    answer
}

fn take(core: &mut Core, connection: &str, params: &Value) -> Result<Value> {
    let told: PaneViewBindParams = model::typed_params(params)?;
    let terminal = super::terminal_of(
        core,
        connection,
        "Only the harness of a terminal pane tells its session",
    )?;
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
    let ready = told
        .source
        .is_some_and(|source| harness.prompt.ready_starts.contains(&source.as_str()));
    let bound = Bound {
        harness,
        session: told.session_id,
        reported,
        terminal: terminal.clone(),
        attempts: Vec::new(),
    };
    set(core, bound, Some(ready), told.attempt_id)?;
    model::to_value(&PaneViewBindResult {
        pane_id: terminal.pane_id,
        harness: harness.id.to_owned(),
    })
}

/// Binds the pane to the conversation its harness's log names (contract 28, section 3, the third
/// way): the same as if the harness had told it, for the process the pane runs now.
pub(super) fn adopt(
    core: &mut Core,
    pane_id: &str,
    harness: &'static Harness,
    session: String,
) -> Result<()> {
    let Some(running) = core
        .panes
        .get(pane_id)
        .filter(|running| !running.stored.closed)
    else {
        return Ok(());
    };
    let terminal = TerminalInstance {
        pane_id: pane_id.to_owned(),
        instance_key: running.stored.instance_key.clone(),
        generation: running.stored.pane.generation,
    };
    set(
        core,
        Bound {
            harness,
            session,
            reported: None,
            terminal,
            attempts: Vec::new(),
        },
        None,
        None,
    )
}

/// Keeps what a pane's harness said of its session, and starts the pane's view again for it when
/// it is another than the one held. `ready` is what the harness's own hook says of its prompt;
/// the log says nothing of it, and another session found there leaves it unknown. `attempt` names
/// the run of the hook that says it: a second try of one already heard changes nothing.
fn set(
    core: &mut Core,
    mut bound: Bound,
    ready: Option<bool>,
    attempt: Option<String>,
) -> Result<()> {
    let pane_id = bound.terminal.pane_id.clone();
    let service = core.rendered_views_mut();
    bound.attempts = service
        .bound
        .get(&pane_id)
        .filter(|held| held.terminal == bound.terminal)
        .map(|held| held.attempts.clone())
        .unwrap_or_default();
    let named = attempt.is_some();
    if let Some(attempt) = attempt {
        if bound.attempts.contains(&attempt) {
            return Ok(());
        }
        bound.attempts.push(attempt);
        if bound.attempts.len() > ATTEMPTS_HELD {
            bound.attempts.remove(0);
        }
    }
    let changed = service
        .bound
        .get(&pane_id)
        .is_none_or(|held| !held.same(&bound));
    let ready = ready.or(changed.then_some(false));
    // A hook that names no run of itself: a start of the session already bound, told once the
    // harness is past its start, is taken for its second try, and a turn may run by then.
    let (_, started, _) = super::say::gates(core, &pane_id);
    let again = !named && !changed && started && ready == Some(true);
    if let Some(ready) = ready.filter(|_| !again) {
        super::say::session_told(core, &bound.terminal, ready);
    }
    let service = core.rendered_views_mut();
    service.bound.insert(pane_id.clone(), bound);
    if changed {
        // What was read for the old session is not this pane's any more; a client that reads
        // takes the new one up.
        service.entries.remove(&pane_id);
        let changed = PaneViewChangedEvent {
            pane_id,
            state: RenderedViewState::Pending,
            last_seq: "0".into(),
        };
        core.transient_event(event::PANE_VIEW_CHANGED, model::to_value(&changed)?)?;
    }
    Ok(())
}

/// What `pane_id`'s harness told the engine, while the pane runs the process that told it.
pub(super) fn told(core: &Core, pane_id: &str) -> Option<Binding> {
    let bound = core.rendered_views().bound.get(pane_id)?;
    current(core, bound).then(|| Binding {
        source: Record::File(bound.harness),
        session: bound.session.clone(),
        reported: bound.reported.clone(),
    })
}

/// The registry id of the harness the process of `pane_id` told the engine it is.
pub(super) fn told_harness<'a>(core: &'a Core, pane_id: &str) -> Option<&'a str> {
    let bound = core.rendered_views().bound.get(pane_id)?;
    current(core, bound).then_some(bound.harness.id)
}

/// Lets go of what the panes that closed, or that run another process now, were told.
pub(super) fn forget_stale(core: &mut Core) {
    let stale: Vec<String> = core
        .rendered_views()
        .bound
        .iter()
        .filter(|(_, bound)| !current(core, bound))
        .map(|(pane, _)| pane.clone())
        .collect();
    for pane in stale {
        core.rendered_views_mut().bound.remove(&pane);
    }
}

fn current(core: &Core, bound: &Bound) -> bool {
    require_current(&core.panes, &bound.terminal).is_ok()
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
