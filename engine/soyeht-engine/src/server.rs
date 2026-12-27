use crate::{
    admission::Admission,
    agents::catalog::prepare_catalog,
    commit_marks::Mark,
    core::Core,
    core_lock::{self, Shared},
    dispatch::Outcome,
    errors::{self, Error},
    hooks::Hooks,
    listeners::{Accept, Origin, serve_local, serve_tcp},
    model, network,
    offload::Offload,
    operation_log::{OperationTimer, connection_close_record, logged_method, operation_pane_id},
    outbox::{self, CloseReason, Outbox},
    pairing_peers::ListenerKind,
    transport,
};
use serde_json::Value;
use soyeht_platform::{
    fs::{ENGINE_LOCK, LockError, lock_singleton_at_start},
    local::{BindError, asynchronous::Listener},
    log,
    shutdown::Stop,
};
use soyeht_protocol::{
    AttachmentRef,
    attachment::attachment_frames,
    frame::Frame,
    profile::{ENGINE_SOCKET, Profile},
};
use std::{
    collections::VecDeque,
    fs::{self, File},
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc};

pub(crate) mod event_replay;

/// Requests of one connection whose reply may overtake the ones behind it, in progress at once.
/// A connection with this many waits for one to finish before it reads the next request.
const CONCURRENT_OFFLOADS: usize = 8;

pub(crate) struct CatalogJob {
    method: String,
    params: Value,
    request_id: Value,
    outbox: Outbox,
    operation: OperationTimer,
}

fn coalesce_catalog_jobs(
    active: CatalogJob,
    pending: &mut VecDeque<CatalogJob>,
) -> Vec<CatalogJob> {
    let mut recipients = vec![active];
    let mut remaining = VecDeque::new();
    while let Some(waiting) = pending.pop_front() {
        if waiting.method == recipients[0].method && waiting.params == recipients[0].params {
            recipients.push(waiting);
        } else {
            remaining.push_back(waiting);
        }
    }
    *pending = remaining;
    recipients
}

const CATALOG_QUEUE_CAPACITY: usize = 128;

pub struct Config {
    pub directory: PathBuf,
    /// Which installed copy of Soyeht this engine is.
    pub profile: &'static Profile,
    pub listen: Vec<SocketAddr>,
    /// Also listen on every tailnet address on this port, following them as they come and go.
    pub tailnet_port: Option<u16>,
    /// The supervisor's program, when this engine starts the supervisor again after losing it
    /// (ADR 0108). `None` when something else keeps the supervisor alive.
    pub supervisor_program: Option<PathBuf>,
    /// What the engine does on a test's behalf; [`NoHooks`](crate::hooks::NoHooks) in a product.
    pub hooks: Arc<dyn Hooks>,
}

fn singleton(directory: &Path) -> crate::errors::Result<File> {
    match lock_singleton_at_start(directory, ENGINE_LOCK) {
        Ok(lock) => Ok(lock),
        Err(LockError::Held) => Err(Error::AlreadyRunning),
        Err(LockError::Io(error)) => Err(error.into()),
    }
}

pub async fn run(config: Config) -> crate::errors::Result<Stop> {
    if config
        .listen
        .iter()
        .any(|a| !network::permitted_address(a.ip()))
    {
        return Err(Error::ListenerAddressNotPermitted);
    }
    let _lock = singleton(&config.directory)?;
    let mut core = Core::open_with(&config.directory, config.hooks)?;
    core.use_port_of(config.profile);
    core.host.power.use_helper_of(config.profile);
    if let Some(program) = config.supervisor_program {
        core.restart_supervisor_with(program);
    }
    let core = crate::push::share(core, &config.directory);
    let (catalog_tx, catalog_rx) = mpsc::channel(CATALOG_QUEUE_CAPACITY);
    tokio::spawn(catalog_worker(Arc::clone(&core), catalog_rx));
    let socket = config.directory.join(ENGINE_SOCKET);
    let local = match Listener::bind(&socket) {
        Ok(listener) => listener,
        Err(BindError::PathNotEndpoint) => return Err(Error::SocketPathNotSocket),
        Err(BindError::Io(error)) => return Err(error.into()),
    };
    let mut tasks = tokio::task::JoinSet::new();
    let reachability = network::fixed_reachability(&config.listen);
    core_lock::with(&core, "reachability", move |state| {
        state.host.reach(reachability);
        Ok(())
    })
    .await?;
    let logout = crate::machine::learn(&core).await?;
    let accept = Accept {
        profile: config.profile,
        core: Arc::clone(&core),
        admission: Admission::default(),
        catalog_tx: catalog_tx.clone(),
    };
    for address in config.listen {
        let listener = network::listen(address)?;
        network::update_pair_address(&core, listener.local_addr()?).await?;
        let serving = serve_tcp(listener, accept.clone(), ListenerKind::Fixed);
        tasks.spawn(async move { Ok::<(), Error>(serving.await?) });
    }
    if let Some(port) = config.tailnet_port {
        let serve = accept.clone();
        let serve = Box::new(move |listener| {
            tokio::spawn(serve_tcp(listener, serve.clone(), ListenerKind::Tailnet))
        });
        let tailnet = network::TailnetListeners::system(port, serve);
        tasks.spawn(network::follow_tailnet(tailnet, Arc::clone(&core)).await?);
    }
    tasks.spawn(serve_local(local, accept));
    tasks.spawn(crate::tick::run(Arc::clone(&core)));
    tasks.spawn(crate::machine::follow_logout(Arc::clone(&core), logout));
    println!(
        "{}",
        serde_json::json!({"event":"engine.ready","socket":socket,"version":env!("CARGO_PKG_VERSION")})
    );
    let requested = soyeht_platform::shutdown::requested()?;
    // A task that ended with an error still lets the engine record what waits before it stops.
    let ended = tokio::select! {
        stop = requested => Ok(stop),
        result = tasks.join_next() => match result {
            Some(result) => result
                .map_err(Error::Join)
                .and_then(|ended| ended)
                .map(|()| Stop::Asked),
            None => Ok(Stop::Asked),
        },
    };
    tasks.abort_all();
    crate::keep_awake::release(&core).await;
    let stopped = async {
        core_lock::with(&core, "shutdown", |state| {
            // The outcomes of inputs that wait for the next one are recorded before the engine
            // ends.
            errors::log_if_failed(
                "engine.input_receipts_not_recorded",
                state.flush_all_input_receipts(),
            );
            for client in state.clients.values() {
                client.outbox.close(CloseReason::ServerShutdown);
            }
            Ok(())
        })
        .await?;
        crate::last_follow_ups::finish(&core).await;
        fs::remove_file(socket)?;
        Ok::<(), Error>(())
    }
    .await;
    soyeht_platform::program::after_stopping(ended, stopped, |error| {
        errors::log_if_failed("engine.stop_incomplete", Err(error));
    })
}

pub(crate) async fn connection(
    core: Shared,
    catalog_tx: mpsc::Sender<CatalogJob>,
    origin: Origin,
    mut reader: transport::Reader,
    writer: transport::Writer,
) {
    let local = origin.is_local();
    let connecting = core_lock::with(&core, "connect", move |state| {
        let (outbox, receiver) = outbox::channel_of(state.marks().clone());
        let id = origin.connect(state, outbox.clone())?;
        Ok((id, outbox, receiver))
    });
    let (id, outbox, receiver) = match connecting.await {
        Ok(connected) => connected,
        Err(error) => return log::failure("engine.connection_refused", &error),
    };
    let liveness = (!local).then(|| crate::frames::Liveness::new(crate::frames::REMOTE_KEEPALIVE));
    let mut write_task = tokio::spawn(crate::frames::write_frames(
        receiver,
        writer,
        liveness.clone(),
    ));
    let mut reading = Box::pin(read_requests(
        Arc::clone(&core),
        &catalog_tx,
        &id,
        &outbox,
        &mut reader,
        crate::frames::Reading::new(liveness.as_deref()),
    ));
    let reason = tokio::select! {
        reason=&mut reading=>reason,
        result=&mut write_task=>{
            if outbox.has_answered_last() {
                // What the client sent before it read the answer, left unread, would make the
                // system reset the socket and could take the answer with it: it is read, and
                // thrown away, until the client closes too.
                // ignored: a client that does not close is not waited for any longer.
                let _ = tokio::time::timeout(outbox::READ_ON, &mut reading).await;
            }
            result.unwrap_or(CloseReason::WorkerFailed)
        }
    };
    outbox.close(reason);
    write_task.abort();
    let departed = id.clone();
    if let Err(error) = core_lock::with(&core, "disconnect", move |state| {
        state.disconnect(&departed)
    })
    .await
    {
        // A poisoned lock leaves the client and its waiters registered: say why.
        log::failure_with(
            "engine.disconnect_cleanup_failed",
            &[("connectionId", &id)],
            &error,
        );
    }
    connection_close_record(&id, local, reason).emit();
}

async fn read_requests(
    core: Shared,
    catalog_tx: &mpsc::Sender<CatalogJob>,
    id: &str,
    outbox: &Outbox,
    reader: &mut transport::Reader,
    mut reading: crate::frames::Reading<'_>,
) -> CloseReason {
    let concurrent = Arc::new(Semaphore::new(CONCURRENT_OFFLOADS));
    loop {
        let frame = match reading.next_frame(&core, id, reader).await {
            // Thrown away; `connection` says why it is read at all.
            Ok(_) if outbox.is_closed() => continue,
            Ok(Frame::Json(bytes)) => bytes,
            Ok(Frame::Attachment { header, bytes }) => {
                let connection = id.to_owned();
                let accepted = core_lock::with(&core, "attachment", move |state| {
                    state.attachment_chunk(&connection, header, &bytes)
                })
                .await;
                if accepted.is_err() {
                    return CloseReason::InvalidFrame;
                }
                continue;
            }
            Ok(Frame::Terminal { .. }) => return CloseReason::InvalidFrame,
            Err(reason) => return reason,
        };
        let Ok(request) = serde_json::from_slice::<Value>(&frame) else {
            return CloseReason::InvalidJson;
        };
        if request.get("method").is_none() {
            let connection = id.to_owned();
            let accepted = core_lock::with(&core, "web_host_response", move |state| {
                state.web_host_response(&connection, request)
            })
            .await;
            if accepted.is_err() {
                return CloseReason::InvalidFrame;
            }
            continue;
        }
        let method = request["method"].as_str().map_or("unknown", logged_method);
        let pane_id = operation_pane_id(method, &request).map(str::to_owned);
        let operation = OperationTimer::start(id, method, pane_id);
        let request_id = request["id"].clone();
        let failed_handshake =
            reading.ends_when_refused(request["method"].as_str().unwrap_or_default());
        let connection = id.to_owned();
        let (outcome, mark) = core_lock::with_mark(&core, "dispatch", move |state| {
            core_lock::name_hold(method);
            state.dispatch(&connection, request)
        })
        .await;
        let (outcome, mark) = resolve_offload(&core, outcome, mark, true).await;
        let outcome = match outcome {
            Ok(Outcome::Offload(offload)) => {
                // Its reply goes out when the work is done. The requests behind it do not wait.
                let Ok(permit) = Arc::clone(&concurrent).acquire_owned().await else {
                    return CloseReason::WorkerFailed;
                };
                tokio::spawn(answer_concurrent(
                    Arc::clone(&core),
                    outbox.clone(),
                    Concurrent {
                        method,
                        request_id,
                        operation,
                        offload,
                        mark,
                    },
                    permit,
                ));
                continue;
            }
            other => other,
        };
        let outcome = match outcome {
            Ok(Outcome::Catalog { method, params }) => {
                let job = CatalogJob {
                    method,
                    params,
                    request_id,
                    outbox: outbox.clone(),
                    operation,
                };
                if let Err(error) = catalog_tx.try_send(job) {
                    match error {
                        mpsc::error::TrySendError::Full(job) => {
                            let failure = errors::slow_consumer("Catalogue queue is full; retry");
                            job.operation
                                .finish_status("error", Some(&errors::kind(&failure)));
                            let Ok(frame) = model::failure(job.request_id, errors::wire(failure))
                            else {
                                return CloseReason::WorkerFailed;
                            };
                            if !outbox.send(frame) {
                                return outbox.close_reason().unwrap_or(CloseReason::WriterStopped);
                            }
                        }
                        mpsc::error::TrySendError::Closed(job) => {
                            job.operation.finish_status("worker_failed", None);
                            return CloseReason::WorkerFailed;
                        }
                    }
                }
                continue;
            }
            other => other,
        };
        let (outcome, mark) =
            event_replay::resolve(&core, id, outbox, &request_id, outcome, mark).await;
        operation.finish(&outcome);
        if let Err(reason) =
            send_outcome(outbox, method, request_id, failed_handshake, outcome, mark).await
        {
            return reason;
        }
    }
}

/// A request whose work runs while the connection reads the next ones.
struct Concurrent {
    method: &'static str,
    request_id: Value,
    operation: OperationTimer,
    offload: Offload,
    /// Of the hold that gave the work.
    mark: Mark,
}

async fn answer_concurrent(
    core: Shared,
    outbox: Outbox,
    request: Concurrent,
    _permit: OwnedSemaphorePermit,
) {
    let offload = Ok(Outcome::Offload(request.offload));
    let (outcome, mark) = resolve_offload(&core, offload, request.mark, false).await;
    request.operation.finish(&outcome);
    if let Err(reason) = send_outcome(
        &outbox,
        request.method,
        request.request_id,
        false,
        outcome,
        mark,
    )
    .await
    {
        outbox.close(reason);
    }
}

/// `Ok` when a frame was queued, the reason the connection closed when it was not.
fn queued(outbox: &Outbox, sent: bool) -> Result<(), CloseReason> {
    if sent {
        Ok(())
    } else {
        Err(outbox.close_reason().unwrap_or(CloseReason::WriterStopped))
    }
}

async fn send_outcome(
    outbox: &Outbox,
    method: &str,
    request_id: Value,
    failed_handshake: bool,
    outcome: crate::errors::Result<Outcome>,
    mark: Mark,
) -> Result<(), CloseReason> {
    match outcome {
        Ok(Outcome::Reply(result)) => {
            let Ok(frame) = model::response(method, request_id, result) else {
                return Err(CloseReason::WorkerFailed);
            };
            queued(outbox, outbox.send_answer(frame, method, mark))?;
        }
        Ok(Outcome::Attachment {
            result,
            reference,
            bytes,
        }) => {
            let answer = model::response(method, request_id, result)
                .map_err(|_| CloseReason::WorkerFailed)?;
            send_attachment_response(outbox, method, answer, &reference, &bytes, mark)?;
        }
        Ok(Outcome::Queued) => (),
        Ok(Outcome::Snapshot { parts, result }) => {
            for part in parts {
                if outbox.write_page(part, mark).await.is_err() {
                    return Err(outbox
                        .close_reason()
                        .unwrap_or(CloseReason::SnapshotWriteFailed));
                }
            }
            let Ok(frame) = model::response(method, request_id, result) else {
                return Err(CloseReason::WorkerFailed);
            };
            queued(outbox, outbox.send_answer(frame, method, mark))?;
        }
        Ok(Outcome::Offload(_))
        | Ok(Outcome::Catalog { .. })
        | Ok(Outcome::EventReplay { .. })
        | Err(Error::Join(_)) => {
            return Err(CloseReason::WorkerFailed);
        }
        Err(error) if failed_handshake => {
            let Ok(frame) = model::failure(request_id, errors::wire(error)) else {
                return Err(CloseReason::WorkerFailed);
            };
            // ignored: best effort: the connection closes as rejected whether or not the error page lands.
            let _ = tokio::time::timeout(outbox::LAST_FRAME, outbox.write_page(frame, mark)).await;
            return Err(CloseReason::HandshakeRejected);
        }
        Err(error) => {
            let Ok(frame) = model::failure(request_id, errors::wire(error)) else {
                return Err(CloseReason::WorkerFailed);
            };
            queued(outbox, outbox.send_answer(frame, method, mark))?;
        }
    }
    Ok(())
}

/// Catalog requests share one worker across all connections. Identical requests
/// waiting behind the active scan receive its result instead of starting more scans.
async fn catalog_worker(core: Shared, mut rx: mpsc::Receiver<CatalogJob>) {
    let mut pending = VecDeque::new();
    loop {
        let job = match pending.pop_front() {
            Some(job) => job,
            None => match rx.recv().await {
                Some(job) => job,
                None => break,
            },
        };
        let result = catalog_result(Arc::clone(&core), &job.method, &job.params).await;
        while let Ok(waiting) = rx.try_recv() {
            pending.push_back(waiting);
        }
        let recipients = coalesce_catalog_jobs(job, &mut pending);
        let (status, kind) = match &result {
            Ok(_) => ("reply", None),
            Err(error) => ("error", Some(errors::kind(error))),
        };
        let (value, wire_error) = match result {
            Ok(value) => (Some(value), None),
            Err(error) => (None, Some(errors::wire(error))),
        };
        for recipient in recipients {
            recipient.operation.finish_status(status, kind.as_ref());
            if recipient.outbox.is_closed() {
                continue;
            }
            let frame = match (&value, &wire_error) {
                (Some(value), _) => {
                    model::response(&recipient.method, recipient.request_id, value.clone())
                }
                (_, Some(error)) => model::failure(recipient.request_id, error.clone()),
                _ => continue,
            };
            if let Ok(frame) = frame {
                // A refused send already closed that outbox with its own reason.
                recipient.outbox.send(frame);
            }
        }
    }
}

async fn catalog_result(
    core: Shared,
    method: &str,
    params: &Value,
) -> crate::errors::Result<Value> {
    // A custom-harness mutation may land while the filesystem scan runs. Retry
    // against the newer catalogue rather than publishing that stale snapshot.
    for _ in 0..3 {
        let (directory, session_harnesses, epoch) =
            core_lock::with(&core, "catalog_snapshot", |state| {
                let ids = state.agents.harness_ids();
                Ok((state.directory.clone(), ids, state.agents.catalog_epoch()))
            })
            .await?;
        let worker_method = method.to_owned();
        let worker_params = params.clone();
        let prepared = tokio::task::spawn_blocking(move || {
            prepare_catalog(directory, &worker_method, &worker_params, session_harnesses)
        })
        .await
        .map_err(Error::Join)?;
        let (method, params) = (method.to_owned(), params.clone());
        let finalized = core_lock::with(&core, "catalog_finalize", move |state| {
            if state.agents.catalog_epoch() != epoch {
                return Ok(None);
            }
            let finalize_started = Instant::now();
            let result = state.agent_catalog_prepared(prepared?, &params);
            log::event(
                "engine.catalog_finalized",
                &[
                    ("method", &method),
                    (
                        "durationMs",
                        &finalize_started.elapsed().as_millis().to_string(),
                    ),
                ],
            );
            result.map(Some)
        })
        .await?;
        if let Some(result) = finalized {
            return Ok(result);
        }
    }
    Err(errors::resync_required("Catalogue changed during refresh"))
}

/// Runs an offloaded request's work on a blocking thread with no lock, then
/// applies its result under the Core lock (ADR 0079). Late or failed work is
/// answered with the request's timeout error; its result is discarded. The apply
/// step may itself ask to wait again (a delete that waits for the saves it started
/// after the jobs that were running); the request decides how many times. With `in_order` it
/// gives back a wait that lets the requests behind this one go on (`Offload::concurrent`).
async fn resolve_offload(
    core: &Shared,
    mut outcome: crate::errors::Result<Outcome>,
    mut mark: Mark,
    in_order: bool,
) -> (crate::errors::Result<Outcome>, Mark) {
    while let Ok(Outcome::Offload(offload)) = outcome {
        if in_order && offload.is_concurrent() {
            return (Ok(Outcome::Offload(offload)), mark);
        }
        let (timeout, work, expire) = offload.into_parts();
        let apply = match tokio::time::timeout(timeout, tokio::task::spawn_blocking(work)).await {
            Ok(Ok(apply)) => apply,
            Ok(Err(error)) => {
                log::event(
                    "engine.offload_work_failed",
                    &[(
                        "reason",
                        if error.is_panic() {
                            "panicked"
                        } else {
                            "cancelled"
                        },
                    )],
                );
                expire
            }
            // ignored: the deadline passed: the offload's own expiry answers the request.
            Err(_) => expire,
        };
        (outcome, mark) = core_lock::with_mark(core, "offload_apply", apply).await;
    }
    (outcome, mark)
}

fn send_attachment_response(
    outbox: &Outbox,
    method: &str,
    answer: Frame,
    reference: &AttachmentRef,
    bytes: &[u8],
    mark: Mark,
) -> Result<(), CloseReason> {
    let frames = attachment_frames(reference, bytes).map_err(|_| CloseReason::WorkerFailed)?;
    let wait = outbox.wait_for(mark);
    for frame in frames {
        if !outbox.send_ordered(frame, wait) {
            return Err(outbox.close_reason().unwrap_or(CloseReason::WriterStopped));
        }
    }
    if !outbox.send_ordered_answer(answer, method, wait) {
        return Err(outbox.close_reason().unwrap_or(CloseReason::WriterStopped));
    }
    Ok(())
}

#[cfg(test)]
mod catalog_tests;
#[cfg(test)]
mod event_replay_tests;
#[cfg(test)]
mod handshake_tests;
#[cfg(test)]
mod mark_tests;
#[cfg(test)]
mod tests {
    use super::*;
    use soyeht_protocol::method;
    use std::time::Duration;

    /// The close that waits for the answer to `device.revoke`, with `outcome` as the result of that
    /// request: whether the frame sent is the one that closes the connection.
    async fn closes_after(outcome: crate::errors::Result<Outcome>) -> bool {
        let (outbox, mut receiver) = outbox::channel();
        outbox.close_after_answer(CloseReason::DeviceRevoked, method::DEVICE_REVOKE);
        send_outcome(
            &outbox,
            method::DEVICE_REVOKE,
            serde_json::json!(1),
            false,
            outcome,
            Mark::NONE,
        )
        .await
        .unwrap();
        let packet = receiver.next().await.unwrap().unwrap();
        packet.closes_connection() == Some(CloseReason::DeviceRevoked)
    }

    #[tokio::test]
    async fn the_answer_of_a_request_that_failed_takes_the_close_armed_for_it_too() {
        assert!(closes_after(Err(errors::not_found("Device not found"))).await);
        // A result the contract accepts: with `contract-checks` a result that does not match
        // `DeviceRevokeResult` is not an answer at all.
        assert!(
            closes_after(Ok(Outcome::Reply(
                serde_json::json!({"deviceId": "device-1"})
            )))
            .await
        );
    }

    #[test]
    fn repeated_catalog_requests_share_the_active_scan_but_distinct_requests_wait() {
        fn job(method: &str, params: Value, request_id: u64) -> CatalogJob {
            CatalogJob {
                method: method.into(),
                params,
                request_id: serde_json::json!(request_id),
                outbox: outbox::channel().0,
                operation: OperationTimer::start_with(
                    "test",
                    logged_method(method),
                    None,
                    chrono::Utc::now(),
                    Instant::now(),
                    |_| {},
                ),
            }
        }
        let scan = serde_json::json!({"rescan":true,"limit":64});
        let active = job("harness.list", scan.clone(), 1);
        let mut pending = VecDeque::from([
            job("harness.list", scan.clone(), 2),
            job("model.list", serde_json::json!({"harness":"other"}), 3),
            job("harness.list", scan, 4),
        ]);
        let joined = coalesce_catalog_jobs(active, &mut pending);
        assert_eq!(
            joined.iter().map(|job| &job.request_id).collect::<Vec<_>>(),
            [
                &serde_json::json!(1),
                &serde_json::json!(2),
                &serde_json::json!(4),
            ]
        );
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].request_id, 3);
    }

    #[tokio::test]
    async fn offloaded_request_timeout_returns_an_error_instead_of_waiting_forever() {
        let directory =
            std::env::temp_dir().join(format!("soyeht-offload-timeout-{}", uuid::Uuid::new_v4()));
        let core = Arc::new(std::sync::Mutex::new(Core::open(&directory).unwrap()));
        // The work goes on until the request has been answered.
        let (release, gate) = std::sync::mpsc::channel::<()>();
        let offload = crate::offload::Offload::new(
            "bounded work timed out",
            Duration::from_millis(5),
            move || {
                gate.recv_timeout(Duration::from_secs(30)).ok();
                Ok(())
            },
            |_, result| result.map(|()| Outcome::Queued),
        );
        let result = resolve_offload(&core, Ok(Outcome::Offload(offload)), Mark::NONE, false)
            .await
            .0;
        assert!(matches!(
            result,
            Err(Error::Internal(message)) if message == "bounded work timed out"
        ));
        release.send(()).unwrap();
        drop(core);
        std::fs::remove_dir_all(directory).unwrap();
    }
}
