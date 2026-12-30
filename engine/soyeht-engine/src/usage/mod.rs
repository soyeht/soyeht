//! Subscription usage: the readers' host, the background schedule, persistence and wire
//! publication. The engine is the only component that reads usage; clients only display it.

#[cfg(target_os = "macos")]
mod browser;
#[cfg(feature = "test-hooks")]
mod fixture_host;
#[cfg(test)]
mod follow_tests;
mod host;
mod pane_model;
mod process;
mod service;
mod terminal;
#[cfg(test)]
pub(crate) mod tests;

#[cfg(feature = "test-hooks")]
pub use fixture_host::FixtureHost;
pub use host::SystemHost;
pub(crate) use pane_model::opencode_model;
pub use service::{PreparedRefresh, Service};

use crate::{
    core::Core,
    core_lock::{self, Shared},
    dispatch::Outcome,
    errors::{self, Result},
    offload::Offload,
    ports::StorePort,
    streak::Streak,
};
use serde_json::{Value, json};
use service::{Committed, ManualRefusal, RefreshBatch};
use soyeht_platform::log::{self, Failure as _};
use soyeht_protocol::{
    UsageActivity, UsageListResult, UsageReading, UsageRefreshParams, UsageRefreshResult,
    UsageWindow, event, method,
};
use soyeht_store::usage::StoredUsageReading;
use soyeht_usage::{Activity, Reading, Window, host::Host};
use std::{path::Path, sync::Arc, time::Duration};

/// How often the background schedule looks for due providers.
const SCHEDULE_TICK: Duration = Duration::from_secs(15);
/// Each source chain bounds its own waits; this bounds a whole click.
const REFRESH_TIMEOUT: Duration = Duration::from_secs(120);

/// A manual `usage.refresh` whose sources are read after the engine lock is released.
pub struct PreparedUsageRefresh {
    connection: String,
    params: Value,
    refresh: PreparedRefresh,
}

impl PreparedUsageRefresh {
    pub fn read(self) -> (FinishUsageRefresh, RefreshBatch) {
        let batch = self.refresh.read();
        (
            FinishUsageRefresh {
                connection: self.connection,
                params: self.params,
            },
            batch,
        )
    }
}

pub struct FinishUsageRefresh {
    connection: String,
    params: Value,
}

impl Core {
    pub fn usage_list(&self) -> Result<Value> {
        let now_sec = nonnegative_time(self.clock.now_unix());
        serde_json::to_value(UsageListResult {
            providers: self
                .usage
                .providers()
                .iter()
                .map(|provider| wire_reading(&self.usage.shown(provider, now_sec)))
                .collect(),
        })
        .map_err(|_| errors::internal("Usage list serialization failed"))
    }

    /// `usage.refresh`: chooses the providers under the Core lock, reads their
    /// sources off it, and commits under it (ADR 0079). A late or failed read
    /// releases its providers.
    pub(crate) fn usage_refresh(&mut self, connection: &str, params: &Value) -> Result<Outcome> {
        let prepared = self.usage_refresh_prepare(connection, params)?;
        let providers = prepared.refresh.providers().to_vec();
        Ok(Outcome::Offload(Offload::new(
            "Usage refresh timed out",
            REFRESH_TIMEOUT,
            move || Ok(prepared.read()),
            move |core, read| match read {
                Ok((finish, batch)) => core.usage_refresh_finish(finish, batch).map(Outcome::Reply),
                Err(error) => {
                    core.usage.abandon(&providers);
                    Err(error)
                }
            },
        )))
    }

    /// Chooses the providers of a click, or refuses it under the per-provider limit.
    pub(crate) fn usage_refresh_prepare(
        &mut self,
        connection: &str,
        params: &Value,
    ) -> Result<PreparedUsageRefresh> {
        let request: UsageRefreshParams = serde_json::from_value(params.clone())
            .map_err(|_| errors::invalid("Invalid usage refresh parameters"))?;
        let now_sec = nonnegative_time(self.clock.now_unix());
        let timestamp = self.clock.timestamp();
        match self
            .usage
            .prepare_manual(request.provider, now_sec, &timestamp, self.usage_hints())
        {
            Ok(refresh) => Ok(PreparedUsageRefresh {
                connection: connection.to_owned(),
                params: params.clone(),
                refresh,
            }),
            Err(ManualRefusal::RateLimited { retry_after_sec }) => Err(errors::rate_limited(
                "Usage refresh is limited per provider",
                retry_after_sec,
            )),
            Err(ManualRefusal::NoMeter) => Err(errors::invalid("That provider has no usage meter")),
        }
    }

    /// Takes in what a refresh found. The first answer is what the rings showed before it.
    fn usage_take_in(&mut self, batch: RefreshBatch) -> (service::Before, Vec<Committed>) {
        let before = self.usage.before();
        let committed = self.usage.commit(batch);
        log_streaks(&committed);
        (before, committed)
    }

    /// Commits a click's readings, stores the fresh ones and publishes every provider.
    pub(crate) fn usage_refresh_finish(
        &mut self,
        finish: FinishUsageRefresh,
        batch: RefreshBatch,
    ) -> Result<Value> {
        let now_sec = nonnegative_time(self.clock.now_unix());
        let (before, committed) = self.usage_take_in(batch);
        let readings: Vec<UsageReading> = committed
            .iter()
            .map(|item| wire_reading(&item.shown.for_display(now_sec)))
            .collect();
        let result = serde_json::to_value(UsageRefreshResult {
            providers: readings.clone(),
        })
        .map_err(|_| errors::internal("Usage refresh serialization failed"))?;
        let events = change_events(&readings)?;
        let to_store = readings_to_store(&committed);
        let mutation = self.mutate(
            &finish.connection,
            method::USAGE_REFRESH,
            &finish.params,
            |change| {
                for (reading, observed_at) in &to_store {
                    change.save_usage_reading(reading, *observed_at)?;
                }
                Ok((result, events))
            },
        );
        let mutation = mutation.inspect_err(|_| self.usage.put_back(before))?;
        Ok(mutation.result)
    }

    /// Marks readings that passed the age limit as `stale` and publishes `usage.changed` once,
    /// with no provider read.
    pub(crate) fn usage_expire_stale(&mut self) -> Result<()> {
        let now_sec = nonnegative_time(self.clock.now_unix());
        let before = self.usage.before();
        let expired = self.usage.expire_stale(now_sec);
        if expired.is_empty() {
            return Ok(());
        }
        let wire: Vec<UsageReading> = expired.iter().map(wire_reading).collect();
        self.usage_commit_scheduled(before, "usage.stale", &[], &wire)
    }

    /// Whether a person's client is connected. An agent holds a connection of its own all day.
    fn person_is_here(&self) -> bool {
        self.clients
            .values()
            .filter_map(|client| client.actor.as_ref())
            .any(|actor| actor.role.is_person())
    }

    /// The providers the background schedule reads now, if any.
    pub(crate) fn usage_automatic_prepare(&mut self) -> Option<PreparedRefresh> {
        if !self.person_is_here() {
            return None;
        }
        let now_sec = nonnegative_time(self.clock.now_unix());
        let timestamp = self.clock.timestamp();
        let hints = self.usage_hints();
        self.usage.prepare_automatic(now_sec, &timestamp, hints)
    }

    /// Commits a background refresh; only readings that changed are published.
    pub(crate) fn usage_automatic_commit(&mut self, batch: RefreshBatch) -> Result<()> {
        let now_sec = nonnegative_time(self.clock.now_unix());
        let (before, committed) = self.usage_take_in(batch);
        let changed: Vec<UsageReading> = committed
            .iter()
            .filter(|item| item.changed || item.fresh)
            .map(|item| wire_reading(&item.shown.for_display(now_sec)))
            .collect();
        let to_store = readings_to_store(&committed);
        if changed.is_empty() && to_store.is_empty() {
            return Ok(());
        }
        self.usage_commit_scheduled(before, "usage.schedule", &to_store, &changed)
    }

    /// Stores and publishes what the schedule changed. A failed commit gives back the readings of
    /// `before`, so the next tick finds the same change again.
    fn usage_commit_scheduled(
        &mut self,
        before: service::Before,
        kind: &str,
        to_store: &[(UsageReading, i64)],
        changed: &[UsageReading],
    ) -> Result<()> {
        let events = change_events(changed)?;
        let mutation = StorePort::mutate(
            &mut self.store,
            "engine",
            &uuid::Uuid::new_v4().to_string(),
            kind,
            |change| {
                for (reading, observed_at) in to_store {
                    change.save_usage_reading(reading, *observed_at)?;
                }
                Ok((json!({}), events))
            },
        );
        let mutation = mutation.map_err(|error| {
            self.usage.put_back(before);
            errors::storage(error)
        })?;
        self.publish(&mutation.events)
    }
}

/// Reads due providers every few seconds. The Core lock is taken only to
/// choose and to commit, never while reading (ADR 0079).
pub async fn schedule(core: Shared) -> Result<()> {
    let mut ticks = tokio::time::interval(SCHEDULE_TICK);
    ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    // A source that stays broken is logged when it starts and when its kind changes, not on
    // every tick.
    let mut failures = Streak::once();
    // A pane moved to another provider, or a client that connects, wakes the schedule before its
    // next tick. With no person's client it waits for one: nobody would see what it reads.
    let woken = core_lock::with(&core, "usage_schedule", |core| Ok(core.usage.woken())).await?;
    let mut alone = false;
    loop {
        tokio::select! {
            _ = ticks.tick(), if !alone => {}
            () = woken.notified() => {}
        }
        let step = core_lock::with(&core, "usage_schedule", |core| {
            if !core.usage.schedules() {
                return Ok(None);
            }
            if !core.person_is_here() {
                return Ok(Some((true, None, None)));
            }
            let stale_err = core
                .usage_expire_stale()
                .err()
                .map(|error| error.failure_kind());
            let prepared = core.usage_automatic_prepare();
            Ok(Some((false, stale_err, prepared)))
        })
        .await?;
        let Some((nobody, stale_err, prepared)) = step else {
            return Ok(());
        };
        alone = nobody;
        if alone {
            continue;
        }
        if let Some(kind) = stale_err
            && failures.fail(&kind)
        {
            log::event("engine.usage_schedule_error", &[("kind", &kind)]);
        }
        let Some(prepared) = prepared else {
            continue;
        };
        let providers = prepared.providers().to_vec();
        let batch = tokio::task::spawn_blocking(move || prepared.read()).await;
        let committed = core_lock::with(&core, "usage_schedule", move |core| {
            Ok(match batch {
                Ok(batch) => core
                    .usage_automatic_commit(batch)
                    .map_err(|error| error.failure_kind()),
                Err(error) => {
                    core.usage.abandon(&providers);
                    Err(if error.is_panic() {
                        "reader_panicked"
                    } else {
                        "reader_cancelled"
                    }
                    .to_owned())
                }
            })
        })
        .await?;
        match committed {
            Ok(()) => {
                failures.succeed();
            }
            Err(kind) => {
                if failures.fail(&kind) {
                    log::event("engine.usage_schedule_error", &[("kind", &kind)]);
                }
            }
        }
    }
}

fn change_events(readings: &[UsageReading]) -> Result<Vec<(String, Value)>> {
    readings
        .iter()
        .map(|reading| Ok((event::USAGE_CHANGED.into(), serde_json::to_value(reading)?)))
        .collect::<serde_json::Result<Vec<_>>>()
        .map_err(|_| errors::internal("Usage event serialization failed"))
}

/// A provider that stays signed out is logged when it starts and then at doubling counts, and a
/// reader that panics when it starts, not on every refresh (the service keeps the streaks).
fn log_streaks(committed: &[Committed]) {
    for item in committed {
        let provider = serde_json::to_value(&item.shown.provider).unwrap_or_default();
        let provider = provider.as_str().unwrap_or_default();
        if item.log_signed_out {
            log::event("engine.usage_signed_out", &[("provider", provider)]);
        }
        if item.log_panicked {
            log::event(
                "engine.usage_reader_failed",
                &[("provider", provider), ("kind", "Panicked")],
            );
        }
    }
}

/// Readings to store on disk, with the time they were read: fresh successes, and an expired plan,
/// which clears the previous reading.
fn readings_to_store(committed: &[Committed]) -> Vec<(UsageReading, i64)> {
    committed
        .iter()
        .filter(|item| item.persist)
        .map(|item| {
            (
                wire_reading(&item.shown),
                i64::try_from(item.shown.observed_at_sec).unwrap_or(i64::MAX),
            )
        })
        .collect()
}

fn nonnegative_time(value: i64) -> u64 {
    u64::try_from(value).unwrap_or(0)
}

/// The engine's usage service, restored from the stored readings: over the real host, whose
/// scratch directories are inside `data_directory`, or over `replacement` (a test's host), which
/// the background schedule does not drive.
pub fn service_over(
    stored: Vec<StoredUsageReading>,
    data_directory: &Path,
    replacement: Option<Arc<dyn Host>>,
) -> Service {
    let (host, schedules) = match replacement {
        Some(host) => (host, false),
        None => (
            Arc::new(SystemHost::new(data_directory)) as Arc<dyn Host>,
            true,
        ),
    };
    Service::restore(
        stored.into_iter().map(restored_reading).collect(),
        host,
        schedules,
    )
}

fn restored_reading(stored: StoredUsageReading) -> Reading {
    Reading {
        provider: stored.reading.provider,
        state: stored.reading.state,
        unavailable_reason: stored.reading.unavailable_reason,
        primary: stored.reading.primary.map(domain_window),
        secondary: stored.reading.secondary.map(domain_window),
        activity: stored.reading.activity.map(domain_activity),
        source: stored.reading.source,
        fetched_at: stored.reading.fetched_at,
        observed_at_sec: nonnegative_time(stored.observed_at_unix_sec),
    }
}

fn domain_window(window: UsageWindow) -> Window {
    Window {
        used: window.used,
        resets_at: window.resets_at,
        label: window.label,
    }
}

fn domain_activity(activity: UsageActivity) -> Activity {
    Activity {
        label: activity.label,
        tokens: u64::try_from(activity.tokens).unwrap_or(0),
        cost_usd: activity.cost_usd,
    }
}

fn wire_activity(activity: &Activity) -> UsageActivity {
    UsageActivity {
        label: activity.label.clone(),
        tokens: i64::try_from(activity.tokens).unwrap_or(i64::MAX),
        cost_usd: activity.cost_usd,
    }
}

fn wire_reading(reading: &Reading) -> UsageReading {
    UsageReading {
        provider: reading.provider.clone(),
        state: reading.state.clone(),
        unavailable_reason: reading.unavailable_reason.clone(),
        primary: reading.primary.as_ref().map(wire_window),
        secondary: reading.secondary.as_ref().map(wire_window),
        activity: reading.activity.as_ref().map(wire_activity),
        source: reading.source.clone(),
        fetched_at: reading.fetched_at.clone(),
    }
}

fn wire_window(window: &Window) -> UsageWindow {
    UsageWindow {
        used: window.used,
        resets_at: window.resets_at.clone(),
        label: window.label.clone(),
    }
}
