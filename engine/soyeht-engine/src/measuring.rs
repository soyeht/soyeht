//! What a test that counts the engine's work sees of it (test hooks only, ADR 0091).
//!
//! With `SOYEHT_TEST_MEASURE_COST` set, the test engine writes one log line for every hold of the
//! Core lock (`test.lock_held`) and one for every request it makes to the supervisor
//! (`test.supervisor_request`). Each carries `commits`, the commits every store of the process has
//! made so far, so a test that reads the log between two points gets the commits, the requests and
//! the lock time of what it did in between. A line at the start of each hold (`test.lock_taken`) with
//! the same `hold` number tells a test which holds are not over yet.

use crate::ports::SupervisorPort;
use soyeht_platform::{hold_cost::Costs, log::Line};
use soyeht_ptyd::wire::{Request, Response};
use std::{
    cell::Cell,
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

static HOLDS: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// The number of the hold this thread has: a hold begins and ends on one thread.
    static HOLD: Cell<u64> = const { Cell::new(0) };
}

fn micros(duration: Duration) -> u64 {
    u64::try_from(duration.as_micros()).unwrap_or(u64::MAX)
}

/// The time of day, which a test compares with its own.
fn since_epoch() -> Duration {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
}

pub(crate) fn lock_taken(purpose: &str) {
    let hold = HOLDS.fetch_add(1, Ordering::Relaxed);
    HOLD.set(hold);
    Line::new("test.lock_taken")
        .field("hold", hold)
        .field("purpose", purpose)
        .emit();
}

pub(crate) fn lock_held(
    purpose: &str,
    method: &str,
    held: Duration,
    costs: &Costs,
    waited: Duration,
) {
    let step = costs.longest_step.as_ref();
    Line::new("test.lock_held")
        .field("hold", HOLD.get())
        .field("purpose", purpose)
        .field("method", method)
        .field("endedUs", micros(since_epoch()))
        .field("heldUs", micros(held))
        .field("sqlUs", micros(costs.sql))
        .field("commitUs", micros(costs.commit))
        .field("checkpointUs", micros(costs.checkpoint))
        .field("segmentUs", micros(costs.segment))
        .field("fileUs", micros(costs.file))
        .field_opt("longestStep", step.map(|(name, _)| name))
        .field_opt("longestStepUs", step.map(|(_, took)| micros(*took)))
        .field("waitedUs", micros(waited))
        .field("commits", soyeht_store::test_support::commits_made())
        .emit();
}

/// The name of a request on the supervisor's wire, which is the serde tag of the variant.
fn kind(request: &Request) -> String {
    serde_json::to_value(request)
        .ok()
        .and_then(|value| value["method"].as_str().map(str::to_owned))
        .unwrap_or_else(|| "unknown".to_owned())
}

/// A link that writes a line for each request and how long its round trip took.
pub(crate) struct Counting(pub(crate) Box<dyn SupervisorPort>);

impl SupervisorPort for Counting {
    fn request(&mut self, request: Request) -> soyeht_ptyd::Result<Response> {
        let kind = kind(&request);
        let started = Instant::now();
        let response = self.0.request(request);
        Line::new("test.supervisor_request")
            .field("kind", kind)
            .field("us", micros(started.elapsed()))
            .field("commits", soyeht_store::test_support::commits_made())
            .emit();
        response
    }

    fn supports(&self, feature: &str) -> bool {
        self.0.supports(feature)
    }

    fn supervisor_id(&self) -> &str {
        self.0.supervisor_id()
    }

    fn supervisor_generation(&self) -> u32 {
        self.0.supervisor_generation()
    }
}
