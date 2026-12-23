//! `Spawn`: starting a process and keeping what it holds, or saying why it did not start.

use super::{Live, OutputState, State, error, lock, reach, start_readers};
use crate::{
    Result,
    pending::Pending,
    process,
    retention::Retention,
    session::Session,
    wire::{Instance, ProcessKind, Response, Spawn},
    wire_kind,
};
use soyeht_protocol::limits;
use std::sync::{Arc, Mutex, atomic::AtomicBool};
use uuid::Uuid;

/// Answers `Spawn`. `session` holds the login session's variables for a terminal, read before the
/// state was taken.
pub(super) fn execute_spawn(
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
