//! Shared catalogue worker for `harness.list` and `model.list`.

use crate::{
    agents::catalog::{PreparedCatalog, prepare_catalog},
    core_lock::{self, Shared},
    errors::{self, Error, Result},
    model,
    operation_log::OperationTimer,
    outbox::Outbox,
};
use serde_json::Value;
use soyeht_platform::log;
use soyeht_protocol::{ModelListParams, method};
use std::{
    collections::{BTreeSet, VecDeque},
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};
use tokio::sync::mpsc;

pub(crate) const CATALOG_QUEUE_CAPACITY: usize = 128;

/// Longest a list may be read before the lists behind it go on. The first read after a start is slow
/// where the system looks at each program, so a client that asks again meanwhile still gets its result.
const CATALOG_TIMEOUT: Duration = Duration::from_secs(30);

/// Maximum blocking catalogue scans running at once, including any that timed out and stayed hung.
const MAX_IN_FLIGHT: usize = 4;

pub(crate) struct CatalogJob {
    pub(super) method: String,
    pub(super) params: Value,
    pub(super) request_id: Value,
    pub(super) outbox: Outbox,
    pub(super) operation: OperationTimer,
}

/// A list by its method and the harness it is of.
type Scan = (String, Option<String>);

#[derive(Default)]
struct InFlight {
    active: Arc<Mutex<Vec<Scan>>>,
}

struct FlightGuard {
    active: Arc<Mutex<Vec<Scan>>>,
    key: Scan,
}

/// What a request reads: its other parameters only choose what is shown of it.
fn scan_of(method: &str, params: &Value) -> Result<Scan> {
    let harness = if method == method::MODEL_LIST {
        Some(model::typed_params::<ModelListParams>(params)?.harness)
    } else {
        None
    };
    Ok((method.to_owned(), harness))
}

impl InFlight {
    fn acquire(&self, key: Scan) -> Result<FlightGuard> {
        let mut active = self.active.lock().unwrap_or_else(PoisonError::into_inner);
        if active.contains(&key) {
            return Err(errors::slow_consumer(
                "Catalogue refresh is already in progress; retry",
            ));
        }
        if active.len() >= MAX_IN_FLIGHT {
            return Err(errors::slow_consumer("Catalogue workers are busy; retry"));
        }
        active.push(key.clone());
        Ok(FlightGuard {
            active: Arc::clone(&self.active),
            key,
        })
    }
}

impl Drop for FlightGuard {
    fn drop(&mut self) {
        let mut active = self.active.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(position) = active.iter().position(|entry| entry == &self.key) {
            active.swap_remove(position);
        }
    }
}

pub(super) fn coalesce_catalog_jobs(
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

/// Catalog requests share one worker across all connections. Identical requests
/// waiting behind the active scan receive its result instead of starting more scans.
pub(super) async fn catalog_worker(core: Shared, rx: mpsc::Receiver<CatalogJob>) {
    let prepare = Arc::new(
        |directory: PathBuf, method: &str, params: &Value, harnesses: BTreeSet<String>| {
            prepare_catalog(directory, method, params, harnesses)
        },
    );
    catalog_worker_with(core, rx, CATALOG_TIMEOUT, prepare).await;
}

type PrepareFn =
    dyn Fn(PathBuf, &str, &Value, BTreeSet<String>) -> Result<PreparedCatalog> + Send + Sync;

pub(super) async fn catalog_worker_with(
    core: Shared,
    mut rx: mpsc::Receiver<CatalogJob>,
    timeout: Duration,
    prepare: Arc<PrepareFn>,
) {
    let in_flight = InFlight::default();
    let mut pending = VecDeque::new();
    loop {
        let job = match pending.pop_front() {
            Some(job) => job,
            None => match rx.recv().await {
                Some(job) => job,
                None => break,
            },
        };
        let result = catalog_result(
            Arc::clone(&core),
            &job.method,
            &job.params,
            timeout,
            &in_flight,
            &prepare,
        )
        .await;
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
    timeout: Duration,
    in_flight: &InFlight,
    prepare: &Arc<PrepareFn>,
) -> Result<Value> {
    let deadline = Instant::now() + timeout;
    // A custom-harness mutation may land while the filesystem scan runs. Retry
    // against the newer catalogue rather than publishing that stale snapshot.
    for _ in 0..3 {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .ok_or_else(|| errors::internal("Catalogue refresh timed out"))?;
        let (directory, session_harnesses, epoch) =
            core_lock::with(&core, "catalog_snapshot", |state| {
                let ids = state.agents.harness_ids();
                Ok((state.directory.clone(), ids, state.agents.catalog_epoch()))
            })
            .await?;
        let guard = in_flight.acquire(scan_of(method, params)?)?;
        let worker_method = method.to_owned();
        let worker_params = params.clone();
        let prepare = Arc::clone(prepare);
        let handle = tokio::task::spawn_blocking(move || {
            let _guard = guard;
            prepare(directory, &worker_method, &worker_params, session_harnesses)
        });
        let prepared = match tokio::time::timeout(remaining, handle).await {
            Ok(joined) => joined.map_err(Error::Join)?,
            // ignored: the deadline passed; the scan stays tracked in `in_flight` until it exits.
            Err(_) => return Err(errors::internal("Catalogue refresh timed out")),
        };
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
