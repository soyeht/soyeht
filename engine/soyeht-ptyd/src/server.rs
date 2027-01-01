use crate::{
    Error, Result,
    child::{Child, Reach},
    io::Output,
    pending::Pending,
    pipe_guard::Guard,
    pty::Resizer,
    registry::Registry,
    retention::Retention,
    session::Session,
    wire::*,
    wire_kind,
};
use soyeht_platform::{
    fs::{LockError, PTYD_LOCK, lock_singleton_at_start},
    local::{BindError, End as _, ProvedListener, Stream, peer_is_same_user, remove_proved},
    log::{self, repeats::Repeats},
    program::Stop,
};
use soyeht_protocol::{
    frame::{read_json, write_json},
    limits,
    profile::PTYD_SOCKET,
};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, Weak, atomic::AtomicBool};
use std::thread;
use std::time::Duration;
use uuid::Uuid;

mod close;
mod foreground;
mod input;
mod linger;
mod spawn;
#[cfg(all(test, unix))]
mod test_rig;
mod watch;

use close::{close_answer, close_many_answer, record_exit};
use watch::{Watchers, hello_refusal, welcome};

struct Live {
    master: Mutex<File>,
    resizer: Option<Resizer>,
    child: Mutex<Child>,
    output: Mutex<OutputState>,
    guard: Option<Mutex<Guard>>,
    exited: AtomicBool,
    read_done: AtomicBool,
    instance_id: String,
    watchers: Arc<Watchers>,
    /// Whether the exit has been announced to the watches: once, after both of the flags above.
    exit_announced: AtomicBool,
    /// Whether the last read of what the terminal runs failed, so a failure that repeats is logged
    /// once and its end is noticed (AGENTS.md, logging).
    foreground_unreadable: AtomicBool,
    /// Whether anything still holds the descriptors of the process ([`Closing::held`]). The last
    /// field, because fields are dropped in order: it goes once the descriptors above are closed.
    /// True once a start has waited for them as long as one may, in vain (`close::waited_out`).
    held: Arc<AtomicBool>,
}

/// A process a close is ending or has ended.
struct Closing {
    live: Weak<Live>,
    /// Alive until every descriptor the supervisor had for the process is closed. That is later
    /// than the answer of the close: the threads that read its output and waited for its exit let
    /// go of theirs when they next run.
    held: Weak<AtomicBool>,
}

struct OutputState {
    retention: Retention,
    pending: Option<Pending>,
    /// A notice for output is on its way to the watches and the engine has not read since. It is
    /// cleared by the read, in the same critical section, so a chunk that arrives after the read
    /// is announced and one that arrives before it is read.
    told: bool,
}

struct State {
    directory: PathBuf,
    supervisor_id: String,
    registry: Registry,
    live: BTreeMap<String, Arc<Live>>,
    /// The processes a close is ending, until nothing holds them any more.
    closing: BTreeMap<String, Closing>,
    active: Option<(String, Stream)>,
    inputs: BTreeMap<String, (String, String, usize)>,
    watchers: Arc<Watchers>,
}

impl State {
    /// A supervisor over `registry`, with no process running and no engine connected.
    fn new(directory: PathBuf, registry: Registry) -> Self {
        Self {
            directory,
            supervisor_id: Uuid::new_v4().to_string(),
            registry,
            live: BTreeMap::new(),
            closing: BTreeMap::new(),
            active: None,
            inputs: BTreeMap::new(),
            watchers: Arc::default(),
        }
    }
}

fn error(kind: &str, message: &str) -> Response {
    Response::Error {
        kind: kind.into(),
        message: message.into(),
    }
}

fn lock<'a, T>(mutex: &'a Mutex<T>, resource: &'static str) -> Result<MutexGuard<'a, T>> {
    mutex.lock().map_err(|_| Error::PoisonedLock(resource))
}

fn send(stream: &mut Stream, response: &Response) -> Result<()> {
    write_json(stream, response)?;
    Ok(())
}

fn refuse(stream: &mut Stream, kind: &str, message: &str) -> Result<()> {
    send(stream, &error(kind, message))
}

/// Serves the engine until it fails. `when_alone` is called once no other supervisor serves
/// `directory`, before anything else is done there: what they share, the log, is this one's from
/// then on. `before_exit` is called before the process ends any other way than by returning from
/// here.
pub fn run(
    directory: &Path,
    when_alone: impl FnOnce(),
    before_exit: impl FnOnce() + Send + 'static,
) -> Result<()> {
    let _lock = match lock_singleton_at_start(directory, PTYD_LOCK) {
        Ok(lock) => lock,
        Err(LockError::Held) => return Err(Error::AlreadyRunning),
        Err(LockError::Io(error)) => return Err(error.into()),
    };
    when_alone();
    let endpoint = directory.join(PTYD_SOCKET);
    // Every connection proves that it can read the secret file beside the socket before the first
    // frame is read (ADR 0160); the engine is the one client that can.
    let listener = match ProvedListener::bind(&endpoint) {
        Ok(listener) => listener,
        Err(BindError::PathNotEndpoint) => return Err(Error::SocketPathNotSocket),
        Err(BindError::Io(error)) => return Err(error.into()),
    };
    let gone_endpoint = endpoint.clone();
    // A supervisor the system asks to stop takes its socket with it too (not on Windows,
    // `stop_request::on_asked`).
    end_when_asked(endpoint.clone());
    let _endpoint = EndpointFile(endpoint);
    // The app or package that holds this program was deleted: end, with the terminals, as the
    // registration of the program no longer restarts it (ADR 0130; not on Windows,
    // `program::on_gone`). A replaced file is not watched: the supervisor keeps running its old
    // program until the person restarts it, so terminals are not lost (ADR 0122, ADR 0130).
    end_when_program_is_gone(soyeht_platform::program::on_gone, gone_endpoint, || {
        let status = soyeht_process::leave(Stop::ProgramGone);
        before_exit();
        std::process::exit(i32::from(status))
    });
    let registry = Registry::load(directory)?;
    let state = Arc::new(Mutex::new(State::new(directory.to_owned(), registry)));
    log::event("ptyd.ready", &[("version", &VERSION.to_string())]);
    loop {
        let stream = accept_next(|| listener.accept(), thread::sleep);
        // The socket's mode and directory keep other users out; this does not depend on them.
        if let Some(reason) = refusal_reason(peer_is_same_user(&stream)) {
            log::event("ptyd.connection_refused", &[("reason", reason)]);
            continue;
        }
        let state = Arc::clone(&state);
        thread::spawn(move || {
            if let Err(error) = linger::after(stream, |stream| connection(stream, state)) {
                CONNECTION_FAILURES.failure(&error);
            }
        });
    }
}

/// The connections that ended with an error. A client can open one after another, so they are
/// counted and not logged one by one.
static CONNECTION_FAILURES: Repeats = Repeats::new("ptyd.connection_failed");

/// How long the accept loop pauses after an error (such as `EMFILE`) so it neither exits nor spins.
const ACCEPT_FAILURE_PAUSE: Duration = Duration::from_millis(50);

/// Waits for the next connection, pausing after any accept error instead of ending the supervisor.
fn accept_next<T>(mut accept: impl FnMut() -> io::Result<T>, mut pause: impl FnMut(Duration)) -> T {
    loop {
        match accept() {
            Ok(stream) => return stream,
            Err(error) => {
                CONNECTION_FAILURES.failure(&error);
                pause(ACCEPT_FAILURE_PAUSE);
            }
        }
    }
}

/// The `reason` of `ptyd.connection_refused` for a peer that runs as another user. These are log
/// reasons, not wire kinds (`wire_kind` is what `Response::Error` carries).
const REFUSED_OTHER_USER: &str = "other_user";
/// The `reason` of `ptyd.connection_refused` for a peer the kernel could not name.
const REFUSED_CREDENTIAL_LOOKUP_FAILED: &str = "credential_lookup_failed";

/// Why a connection is dropped before it says anything, or `None` when it is let through. A peer
/// the kernel could not name is a different reason from a peer that is another user.
fn refusal_reason(peer: io::Result<bool>) -> Option<&'static str> {
    peer.map_or(Some(REFUSED_CREDENTIAL_LOOKUP_FAILED), |same| {
        (!same).then_some(REFUSED_OTHER_USER)
    })
}

/// Starts the watch of the program's file with `start`; when it says the file is gone, removes
/// the endpoint, as stopping does, and calls `exit`. A watch that cannot start is logged and the
/// supervisor runs on.
fn end_when_program_is_gone(
    start: impl FnOnce(Box<dyn FnOnce() + Send>) -> io::Result<()>,
    endpoint: PathBuf,
    exit: impl FnOnce() + Send + 'static,
) {
    let action = Box::new(move || {
        log::event("ptyd.program_gone", &[]);
        drop(EndpointFile(endpoint));
        exit();
    });
    if let Err(error) = start(action) {
        log::failure("ptyd.program_watch_failed", &error);
    }
}

/// When the person or the system asks the supervisor to stop, removes the endpoint and ends. A
/// supervisor that cannot listen for that is ended by the signal, as before.
fn end_when_asked(endpoint: PathBuf) {
    let action = move || {
        drop(EndpointFile(endpoint));
        std::process::exit(0);
    };
    if let Err(error) = soyeht_platform::stop_request::on_asked(action) {
        log::failure("ptyd.stop_watch_failed", &error);
    }
}

/// The endpoint this supervisor listens on, with the secret file beside it; they are removed when
/// the supervisor stops, as the engine removes its own. A supervisor that is killed cannot run
/// this, and the next one replaces what it left.
struct EndpointFile(PathBuf);

impl Drop for EndpointFile {
    fn drop(&mut self) {
        if let Err(error) = remove_proved(&self.0) {
            log::failure("ptyd.endpoint_not_removed", &error);
        }
    }
}

fn connection(stream: &mut Stream, shared: Arc<Mutex<State>>) -> Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    let Some(request) = read_json::<Request>(&mut *stream)? else {
        return Ok(());
    };
    let Request::Hello {
        version,
        engine_generation,
        role,
    } = request
    else {
        return refuse(stream, wire_kind::UNAUTHORIZED, "hello required");
    };
    if role == Role::Watch {
        return watch::serve(stream, &shared, version, engine_generation);
    }
    let connection_id = Uuid::new_v4().to_string();
    {
        let mut state = lock(&shared, "state")?;
        if let Some((kind, message)) = hello_refusal(&state, version, engine_generation) {
            return refuse(stream, kind, message);
        }
        if engine_generation == state.registry.engine_generation && state.active.is_some() {
            return refuse(
                stream,
                wire_kind::ENGINE_CONNECTED,
                "an engine is already connected",
            );
        }
        let prior_generation = state.registry.engine_generation;
        state.registry.engine_generation = engine_generation;
        if let Err(error) = state.registry.save(&state.directory) {
            state.registry.engine_generation = prior_generation;
            log::failure("ptyd.registry_write_failed", &error);
            return refuse(stream, wire_kind::OPERATION_FAILED, &error.to_string());
        }
        if engine_generation != prior_generation {
            // The watches followed the request connection of the generation before this one.
            state.watchers.close_all();
        }
        if let Some((_, old)) = state.active.take() {
            old.end();
        }
        state.active = Some((connection_id.clone(), stream.try_clone()?));
        if let Err(error) = send(stream, &welcome(&state)) {
            state.active = None;
            return Err(error);
        }
    }
    let result: Result<()> = (|| {
        stream.set_read_timeout(None)?;
        let mut session = Session::default();
        while let Some(request) = read_json(&mut *stream)? {
            // Asked with the state released: it can wait for the user's service manager.
            session.before(&request);
            let mut state = lock(&shared, "state")?;
            still_active(&state, &connection_id)?;
            let response = match request {
                // What the terminals run is read with the state released: on Windows it opens a
                // handle per process of a job, which must not stall the terminals' input and output.
                Request::Foreground { instance_ids } => {
                    let asked = foreground::collect(&state, &instance_ids);
                    drop(state);
                    foreground::answer(asked)
                }
                // Ending the processes waits for them, with the state released: a terminal's input
                // and output, and every other request, go on meanwhile.
                Request::Close { instance_id } => close_answer(state, &[instance_id]),
                Request::CloseMany { instance_ids } => close_many_answer(state, &instance_ids),
                // A start that finds no descriptor waits, with the state released, for the ones a
                // close is giving back.
                Request::Spawn(config) => {
                    spawn::answer(state, &shared, &connection_id, &config, &session)?
                }
                request => {
                    let response = execute(&mut state, request)
                        .unwrap_or_else(|e| error(wire_kind::OPERATION_FAILED, &e.to_string()));
                    drop(state);
                    response
                }
            };
            send(stream, &response)?;
        }
        Ok(())
    })();
    let mut state = lock(&shared, "state")?;
    if still_active(&state, &connection_id).is_ok() {
        state.active = None;
    }
    result
}

/// Refuses to go on for a connection that a newer engine's has replaced.
fn still_active(state: &State, connection_id: &str) -> Result<()> {
    match &state.active {
        Some((active, _)) if active == connection_id => Ok(()),
        _ => Err(Error::ConnectionSuperseded),
    }
}

fn execute(state: &mut State, request: Request) -> Result<Response> {
    match request {
        Request::Hello { .. } => execute_hello(),
        Request::List => execute_list(state),
        Request::Spawn(_) => Ok(error(
            wire_kind::OPERATION_FAILED,
            "a start is answered outside the state",
        )),
        Request::Kill { instance_id } => execute_kill(state, &instance_id),
        Request::Close { .. } | Request::CloseMany { .. } => Ok(error(
            wire_kind::OPERATION_FAILED,
            "a close is answered outside the state",
        )),
        Request::PendingInputs => execute_pending_inputs(state),
        Request::Foreground { .. } => Ok(error(
            wire_kind::OPERATION_FAILED,
            "a foreground question is answered outside the state",
        )),
        Request::PendingRequests { instance_id } => execute_pending_requests(state, &instance_id),
        Request::PendingRequestChunk {
            instance_id,
            request_key,
            offset,
        } => execute_pending_request_chunk(state, &instance_id, request_key, offset),
        Request::ConfirmInput { operation_key } => execute_confirm_input(state, &operation_key),
        Request::Input {
            instance_id,
            bytes,
            operation_key,
            fingerprint,
        } => input::write(state, instance_id, bytes, operation_key, fingerprint, None),
        Request::GuardedInput {
            instance_id,
            bytes,
            operation_key,
            fingerprint,
            expected_pid,
        } => input::write(
            state,
            instance_id,
            bytes,
            operation_key,
            fingerprint,
            Some(expected_pid),
        ),
        Request::Resize {
            instance_id,
            cols,
            rows,
            read_through,
        } => execute_resize(state, &instance_id, (cols, rows), read_through.is_some()),
        Request::Drain {
            instance_id,
            from_seq,
        } => execute_drain(state, &instance_id, from_seq),
        Request::Ack { instance_id, seq } => execute_ack(state, &instance_id, seq),
        Request::Watch { .. } => Ok(error(
            wire_kind::OPERATION_FAILED,
            "watching needs a connection with the watch role",
        )),
    }
}

fn execute_hello() -> Result<Response> {
    Ok(error(
        wire_kind::ALREADY_AUTHENTICATED,
        "hello was already accepted",
    ))
}

fn execute_list(state: &State) -> Result<Response> {
    Ok(Response::Instances(
        state
            .registry
            .instances
            .values()
            .filter(|instance| !instance.closed)
            .cloned()
            .collect(),
    ))
}

/// How far ending an instance's process reaches. A guarded process is an agent adapter or a
/// language server, whose whole process tree must go with it.
fn reach(live: &Live) -> Reach {
    reach_for(live.guard.is_some())
}

fn reach_for(guarded: bool) -> Reach {
    if guarded { Reach::Tree } else { Reach::Group }
}

fn execute_kill(state: &State, instance_id: &str) -> Result<Response> {
    let Some(live) = state.live.get(instance_id) else {
        return Ok(error(wire_kind::NOT_FOUND, "process not found"));
    };
    let mut child = lock(&live.child, "child")?;
    if !child.gone()? {
        child.end(reach(live));
    }
    // Keep the live output and registry entry until Close. ACP kill stops a
    // command but leaves its output available to the caller.
    Ok(Response::Ok)
}

fn execute_pending_inputs(state: &State) -> Result<Response> {
    Ok(Response::InputReceipts(
        state.inputs.keys().cloned().collect(),
    ))
}

fn execute_pending_requests(state: &State, instance_id: &str) -> Result<Response> {
    let Some(live) = state.live.get(instance_id) else {
        return Ok(error(wire_kind::NOT_FOUND, "process not found"));
    };
    let output = lock(&live.output, "output")?;
    let Some(pending) = &output.pending else {
        return Ok(error(wire_kind::WRONG_PROCESS_KIND, "ACP pipes required"));
    };
    let (items, recovery_gap) = pending.list();
    Ok(Response::PendingRequests {
        items,
        recovery_gap,
    })
}

fn execute_pending_request_chunk(
    state: &State,
    instance_id: &str,
    request_key: u64,
    offset: usize,
) -> Result<Response> {
    let Some(live) = state.live.get(instance_id) else {
        return Ok(error(wire_kind::NOT_FOUND, "process not found"));
    };
    let output = lock(&live.output, "output")?;
    let Some(pending) = &output.pending else {
        return Ok(error(wire_kind::WRONG_PROCESS_KIND, "ACP pipes required"));
    };
    Ok(match pending.chunk(request_key, offset) {
        Ok(chunk) => Response::PendingRequestChunk(chunk),
        Err(failure) => error(failure.wire_kind(), "pending request could not be read"),
    })
}

fn execute_confirm_input(state: &mut State, operation_key: &str) -> Result<Response> {
    state.inputs.remove(operation_key);
    Ok(Response::Ok)
}

fn execute_resize(state: &State, id: &str, size: (u16, u16), tell: bool) -> Result<Response> {
    let Some(live) = state.live.get(id) else {
        return Ok(error(wire_kind::NOT_FOUND, "process not found"));
    };
    let Some(resizer) = &live.resizer else {
        return Ok(error(
            wire_kind::WRONG_PROCESS_KIND,
            "terminal PTY required",
        ));
    };
    // No output is taken in while the size changes: what is in is of the old size. The thread that
    // reads the terminal holds nothing while it reads, and at most waits here to put in what it read.
    // Meanwhile a program or, on Windows, the console host can be stopped by a full output pipe, and
    // this call waits for neither: on Unix it is one ioctl, and `ResizePseudoConsole` writes a few
    // bytes to the host's signal pipe and returns. The host takes the size a moment later, so there
    // some output after this position can still be of the old size.
    let output = lock(&live.output, "output")?;
    resizer.resize(size.0, size.1)?;
    Ok(if tell {
        Response::Resized {
            end_seq: output.retention.end_seq(),
        }
    } else {
        Response::Ok
    })
}

fn execute_drain(state: &State, instance_id: &str, from_seq: u64) -> Result<Response> {
    let Some(live) = state.live.get(instance_id) else {
        return Ok(error(wire_kind::NOT_FOUND, "process not found"));
    };
    let output = {
        let mut state = lock(&live.output, "output")?;
        // The read and the clearing of the flag are one critical section: output that arrives
        // after it is announced, and output that arrived before it is in what is read.
        state.told = false;
        state.retention.read(
            from_seq,
            limits::TERMINAL_PAYLOAD_BYTES,
            live.exited_and_drained(),
        )
    };
    Ok(match output {
        Ok(output) => Response::Output(output),
        Err(failure) => error(failure.wire_kind(), "invalid output cursor"),
    })
}

fn execute_ack(state: &State, instance_id: &str, seq: u64) -> Result<Response> {
    let Some(live) = state.live.get(instance_id) else {
        return Ok(error(wire_kind::NOT_FOUND, "process not found"));
    };
    Ok(
        match lock(&live.output, "output")?.retention.acknowledge(seq) {
            Ok(()) => Response::Ok,
            Err(failure) => error(failure.wire_kind(), "invalid acknowledgement"),
        },
    )
}

fn start_readers(mut reader: Output, live: Arc<Live>, shared: Arc<Mutex<State>>, key: String) {
    let reading = Arc::clone(&live);
    thread::spawn(move || {
        let mut bytes = [0; 16384];
        loop {
            match reader.read(&mut bytes) {
                Ok(0) => break,
                Ok(count) => {
                    let Ok(mut output) = reading.output.lock() else {
                        log::event("ptyd.output_lock_poisoned", &[]);
                        break;
                    };
                    if let Some(pending) = &mut output.pending {
                        pending.output(&bytes[..count]);
                    }
                    if output.retention.append(&bytes[..count]).is_err() {
                        log::event("ptyd.output_offset_exhausted", &[]);
                        break;
                    }
                    // One notice per read: the flag stays set until the engine reads.
                    let announce = reading.watchers.any() && !output.told;
                    output.told |= announce;
                    let end_seq = output.retention.end_seq();
                    drop(output);
                    if announce {
                        reading.watchers.announce(&Readable {
                            instance_id: reading.instance_id.clone(),
                            end_seq,
                            exited: false,
                        });
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    if reader.wait_readable(Duration::from_secs(1)).is_err() {
                        break;
                    }
                }
                // ignored: EIO is how a pseudoterminal ends when its child exits; any other error ends the reader too.
                Err(_) => break,
            }
        }
        // Closed before the thread lets go of the process, which says that nothing holds it
        // (`Live::held`).
        drop(reader);
        reading.mark_read_done();
    });
    thread::spawn(move || {
        // The wait runs without the child's lock, which a kill or a close takes to end it.
        let waiter = match live.child.lock() {
            Ok(child) => child.exit_waiter(),
            // ignored: the poisoning is logged by name just below
            Err(_) => {
                log::event("ptyd.child_lock_poisoned", &[]);
                live.mark_exited();
                return;
            }
        };
        loop {
            // A wait that failed still gets one look at the child, so an exit that happened is
            // recorded and collected; only a child that is still running makes it give up.
            let wait_failed = match waiter.wait() {
                Ok(()) => false,
                Err(error) => {
                    log::failure("ptyd.child_wait_failed", &error);
                    true
                }
            };
            let exit = match live.child.lock() {
                Ok(mut child) => child.try_wait(),
                // ignored: the poisoning is logged by name just below
                Err(_) => {
                    log::event("ptyd.child_lock_poisoned", &[]);
                    live.mark_exited();
                    break;
                }
            };
            match exit {
                Ok(Some(status)) => {
                    let guarded_code = live.guard.as_ref().and_then(|control| {
                        let Ok(mut control) = control.lock() else {
                            log::event("ptyd.guard_lock_poisoned", &[]);
                            return None;
                        };
                        control.exit_code()
                    });
                    let code = guarded_code.unwrap_or_else(|| status.code().unwrap_or(-1));
                    let Ok(mut state) = shared.lock() else {
                        log::event("ptyd.state_lock_poisoned", &[]);
                        live.mark_exited();
                        break;
                    };
                    // Published after the status, under the lock a `List` takes, so a reader
                    // that sees the process exited also finds its exit status.
                    let durable = record_exit(&mut state, &key, &live.instance_id, code);
                    live.mark_exited();
                    if durable && state.registry.save(&state.directory).is_err() {
                        log::event("ptyd.registry_write_failed", &[]);
                    }
                    break;
                }
                Err(error) => {
                    log::failure("ptyd.child_wait_failed", &error);
                    live.mark_exited();
                    break;
                }
                Ok(None) if wait_failed => {
                    live.mark_exited();
                    break;
                }
                // Not collectable yet, which a wait that returned does not leave: look again
                // after a pause rather than spin.
                Ok(None) => thread::sleep(Duration::from_millis(10)),
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_peer_that_cannot_be_named_is_refused_for_its_own_reason() {
        assert_eq!(refusal_reason(Ok(true)), None);
        assert_eq!(refusal_reason(Ok(false)), Some(REFUSED_OTHER_USER));
        let failed = io::Error::from(io::ErrorKind::InvalidInput);
        assert_eq!(
            refusal_reason(Err(failed)),
            Some(REFUSED_CREDENTIAL_LOOKUP_FAILED)
        );
    }

    #[test]
    fn the_endpoint_file_is_removed_when_the_supervisor_stops() {
        let path = std::env::temp_dir().join(format!("soyeht-endpoint-{}", std::process::id()));
        std::fs::write(&path, "endpoint").unwrap();
        drop(EndpointFile(path.clone()));
        assert!(!path.exists());
        // Removing a file that is already gone is not an error.
        drop(EndpointFile(path));
    }

    #[test]
    fn a_program_that_is_gone_ends_the_supervisor_and_removes_its_endpoint() {
        let path =
            std::env::temp_dir().join(format!("soyeht-gone-endpoint-{}", std::process::id()));
        std::fs::write(&path, "endpoint").unwrap();
        let (ended, waiting) = std::sync::mpsc::channel();
        // The watch says "gone" at once, from its own thread, as the real one does.
        end_when_program_is_gone(
            |action| {
                thread::spawn(action);
                Ok(())
            },
            path.clone(),
            move || ended.send(()).unwrap(),
        );
        waiting.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(
            !path.exists(),
            "the endpoint goes before the supervisor ends"
        );
    }

    #[test]
    fn a_watch_that_cannot_start_leaves_the_supervisor_running() {
        let path =
            std::env::temp_dir().join(format!("soyeht-nowatch-endpoint-{}", std::process::id()));
        std::fs::write(&path, "endpoint").unwrap();
        end_when_program_is_gone(
            |_| Err(io::Error::from(io::ErrorKind::PermissionDenied)),
            path.clone(),
            || panic!("the supervisor must not end"),
        );
        assert!(path.exists());
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn a_failing_accept_pauses_and_keeps_serving() {
        let mut remaining = 2;
        let mut pauses = Vec::new();
        let stream = accept_next(
            || {
                if remaining > 0 {
                    remaining -= 1;
                    Err(io::Error::from(io::ErrorKind::Other))
                } else {
                    Ok(42)
                }
            },
            |duration| pauses.push(duration),
        );
        assert_eq!(stream, 42);
        assert_eq!(pauses, vec![ACCEPT_FAILURE_PAUSE, ACCEPT_FAILURE_PAUSE]);
    }
}
