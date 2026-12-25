//! `Spawn`: starting a process and keeping what it holds, or saying why it did not start.

use super::{Live, OutputState, State, close, error, lock, reach, start_readers, still_active};
use crate::{
    Result,
    child::REAP_LIMIT,
    pending::Pending,
    process,
    retention::Retention,
    session::Session,
    wire::{Instance, ProcessKind, Response, Spawn},
    wire_kind,
};
use soyeht_protocol::limits;
use std::{
    sync::{Arc, Mutex, MutexGuard, atomic::AtomicBool},
    time::Instant,
};
use uuid::Uuid;

/// Answers `Spawn`. A start that finds no descriptor left while a closed process still holds some
/// is made again as they are given back: the close was answered when the process was gone, and the
/// person who closes a terminal to make room for another is owed that room. The engine's other
/// requests wait meanwhile, so the wait has the limit a close has, and a closed process that
/// outlives it is not waited for again.
pub(super) fn answer<'a>(
    mut state: MutexGuard<'a, State>,
    shared: &'a Arc<Mutex<State>>,
    connection_id: &str,
    config: &Spawn,
    session: &Session,
) -> Result<Response> {
    let deadline = Instant::now() + REAP_LIMIT;
    loop {
        // Looked at before the start, so what is given back during it counts.
        let held = close::still_held(&state);
        let response = execute_spawn(&mut state, shared, config.clone(), session)
            .unwrap_or_else(|e| error(wire_kind::OPERATION_FAILED, &e.to_string()));
        drop(state);
        let refused = matches!(&response, Response::Error { kind, .. }
            if kind == wire_kind::TOO_MANY_OPEN_FILES);
        if !refused || held.is_empty() {
            return Ok(response);
        }
        if !close::wait_for_a_release(&held, deadline) {
            // `held` is read again on each turn and the deadline is not moved, so a process that a
            // newer engine's connection closed meanwhile is marked after less than a full wait. It
            // costs one start refused at once, which the engine makes again after 500 ms.
            close::waited_out(&held);
            return Ok(response);
        }
        state = lock(shared, "state")?;
        still_active(&state, connection_id)?;
    }
}

/// Starts the process of `config`. `session` holds the login session's variables for a terminal,
/// read before the state was taken.
fn execute_spawn(
    state: &mut State,
    shared: &Arc<Mutex<State>>,
    config: Spawn,
    session: &Session,
) -> Result<Response> {
    if let Some(existing) = state.registry.instances.get(&config.instance_key) {
        return Ok(if existing.spawn == config {
            Response::Instance(existing.clone())
        } else {
            error(
                wire_kind::IDEMPOTENCY_CONFLICT,
                "spawn key has different parameters",
            )
        });
    }
    let instance_id = Uuid::new_v4().to_string();
    let process::Spawned {
        child,
        input,
        output: reader,
        pid,
        resizer,
        guard,
    } = match process::spawn(&config, &state.directory, &instance_id, session) {
        Ok(spawned) => spawned,
        Err(failure) if failure.out_of_descriptors() => {
            return Ok(error(wire_kind::TOO_MANY_OPEN_FILES, &failure.to_string()));
        }
        Err(failure) if failure.spawn_refused() => {
            // Setup either never starts a child or kills and reaps it before returning an
            // error. No process needs adoption.
            return Ok(error(wire_kind::SPAWN_REFUSED, &failure.to_string()));
        }
        Err(failure) if config.kind == ProcessKind::Pty => {
            // Terminal setup also leaves no process behind, whatever the cause.
            return Ok(error(wire_kind::SPAWN_FAILED, &failure.to_string()));
        }
        Err(failure) => return Err(failure),
    };
    let pipes = config.kind == ProcessKind::PipesAcp;
    let instance = Instance {
        instance_id,
        supervisor_id: state.supervisor_id.clone(),
        pid,
        spawn: config,
        closed: false,
        exit_code: None,
    };
    let live = Arc::new(Live {
        master: Mutex::new(input),
        resizer,
        child: Mutex::new(child),
        output: Mutex::new(OutputState {
            retention: Retention::new(limits::PTY_RETENTION_BYTES)?,
            pending: pipes.then(Pending::default),
            told: false,
        }),
        guard: guard.map(Mutex::new),
        exited: AtomicBool::new(false),
        read_done: AtomicBool::new(false),
        instance_id: instance.instance_id.clone(),
        watchers: Arc::clone(&state.watchers),
        exit_announced: AtomicBool::new(false),
        foreground_unreadable: AtomicBool::new(false),
        held: Arc::default(),
    });
    state
        .registry
        .instances
        .insert(instance.spawn.instance_key.clone(), instance.clone());
    if let Err(failure) = state.registry.save(&state.directory) {
        state
            .registry
            .instances
            .remove(&instance.spawn.instance_key);
        let mut child = lock(&live.child, "child")?;
        child.end(reach(&live));
        return Err(failure);
    }
    state
        .live
        .insert(instance.instance_id.clone(), Arc::clone(&live));
    start_readers(
        reader,
        live,
        Arc::clone(shared),
        instance.spawn.instance_key.clone(),
    );
    Ok(Response::Instance(instance))
}
