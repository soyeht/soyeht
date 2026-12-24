//! The engine tick: apply background results, drain terminal output, pump
//! streams. Each tick holds the Core lock briefly (ADR 0079). The usage
//! schedule starts here too.
//!
//! The tick does not run on a period (ADR 0147, step 1b). Each run ends by asking
//! [`tick_due::wait`] how long the subsystems can do without it, and the loop sleeps that long,
//! or until something raises it. What raises it, and why nothing is left to a timer alone:
//!
//! - a **kick** (`Background::kicker`) says something may have changed: a background job ended,
//!   a request or any other hold of the Core lock that is not the tick's own ended, a file event
//!   arrived. The tick runs once the floor (one tick interval since its last run) has passed;
//! - a **wake** (`Background::woken`) says a result is worth applying at once, as before: a read
//!   that found output, a notice of the supervisor. The tick applies it and pumps now, and runs
//!   in full after the floor;
//! - a **deadline** is what a subsystem asked for in `tick_due`.
//!
//! A run that wrote to the store runs again after the floor, since what it wrote may have given
//! another subsystem work.

use crate::{
    core::Core,
    core_lock::{self, Shared},
    streak::Streak,
    tick_due::FLOOR,
};
use soyeht_platform::log::{self, Failure as _};
use std::time::Duration;
use tokio::time::Instant;

/// The purposes of the holds that are the tick's own: they do not raise it.
pub(crate) const OWN_HOLDS: [&str; 3] = ["tick", "background", "tick_wake"];
/// The least time between the end of a full run and the start of the next. The floor counts from
/// a run's start, so a run that itself took the floor would start the next at once and take the
/// Core lock back to back; a millisecond is far below any deadline and long enough for the
/// request waiting on the lock to take it.
const GAP: Duration = Duration::from_millis(1);
/// Between store prunes.
const PRUNE_EVERY: Duration = Duration::from_secs(60);

/// What one full run of the tick found.
struct Run {
    result: crate::errors::Result<()>,
    /// How long the subsystems can do without the tick from here.
    wait: Duration,
}

/// One full run of the tick, under the Core lock.
fn run_once(core: &mut Core, due_prune: bool) -> Run {
    let changes = core.store.change_counter();
    let output = core.poll_output();
    // After the poll: a prompt it started has already said that its hold ended.
    let drafts = crate::agents::draft::expire(core);
    let streams = core.pump_streams();
    let kept = crate::keep_awake::observe(core);
    let pruned = if due_prune {
        core.store.prune().map_err(crate::errors::storage)
    } else {
        Ok(())
    };
    Run {
        result: pruned.and(output.and(drafts).and(streams)).and(kept),
        wait: wait_after(core, changes),
    }
}

/// How long the tick may sleep after a run that began when the store had written `changes` rows.
/// A run that wrote to the store may have given another subsystem work.
fn wait_after(core: &Core, changes: u64) -> Duration {
    if core.store.change_counter() == changes {
        crate::tick_due::wait(core)
    } else {
        Duration::ZERO
    }
}

/// Runs the tick, and starts the usage schedule beside it. The schedule may
/// end (the test host drives refreshes itself) without ending the engine.
pub(crate) async fn run(core: Shared) -> crate::errors::Result<()> {
    tokio::spawn(crate::usage::schedule(std::sync::Arc::clone(&core)));
    tokio::spawn(crate::keep_awake::watch(std::sync::Arc::clone(&core)));
    let mut streak = Streak::once();
    let (woken, kick) = core_lock::with(&core, "tick_wake", |core| {
        Ok((core.background.woken(), core.background.kicker()))
    })
    .await?;
    // The first run is at once.
    let start = Instant::now();
    // The soonest the next full run may start: the floor from the last start, the gap from the
    // last end.
    let mut earliest = start;
    let mut next = start;
    let mut next_prune = start;
    loop {
        let full = tokio::select! {
            () = tokio::time::sleep_until(next) => true,
            // A job asked to be applied at once (a read that found output): apply it, poll what
            // the read was for and send what it brought now, and leave the rest of the tick to
            // its turn.
            () = woken.notified() => false,
            // Something may have changed: run in full, no sooner than the floor.
            () = kick.notified() => {
                next = next.min(earliest);
                continue;
            }
        };
        let result = if full {
            let started = Instant::now();
            let due_prune = started >= next_prune;
            if due_prune {
                next_prune = started + PRUNE_EVERY;
            }
            let ran =
                core_lock::with(&core, "tick", move |core| Ok(run_once(core, due_prune))).await;
            let (result, wait) = match ran {
                Ok(run) => (run.result, run.wait),
                Err(error) => (Err(error), FLOOR),
            };
            let now = Instant::now();
            let wait = wait
                .min(crate::slow_holds::next_emit_in().unwrap_or(Duration::MAX))
                .min(next_prune.saturating_duration_since(now));
            earliest = (started + FLOOR).max(now + GAP);
            next = earliest.max(now + wait);
            result
        } else {
            let applied = core_lock::with(&core, "background", |core| {
                core.apply_background();
                let polled = core.poll_woken();
                let streams = core.pump_streams();
                polled.and(streams)
            })
            .await;
            // What the result brought goes on from a full run.
            next = next.min(earliest);
            applied
        };
        crate::slow_holds::emit_due();
        match result {
            Ok(()) => {
                streak.succeed();
            }
            Err(error) => {
                if streak.fail(&error.failure_kind()) {
                    log::failure("engine.storage_or_supervisor_error", &error);
                }
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{ports::StorePort, tick_due::CEILING};
    use serde_json::json;

    /// One full run of the tick, for a test that drives the engine's clock.
    pub(crate) fn run_tick(core: &mut Core) -> crate::errors::Result<()> {
        run_once(core, false).result
    }

    #[test]
    fn every_hold_the_tick_takes_is_listed_as_its_own() {
        let source = include_str!("tick.rs");
        let production = source.split("#[cfg(test)]").next().unwrap();
        let used: Vec<&str> = production
            .split("core_lock::with(&core, \"")
            .skip(1)
            .filter_map(|rest| rest.split('"').next())
            .collect();
        assert!(used.len() >= OWN_HOLDS.len(), "found {used:?}");
        for purpose in used {
            assert!(
                OWN_HOLDS.contains(&purpose),
                "the hold `{purpose}` of the tick is not in OWN_HOLDS, so its end would run the tick"
            );
        }
    }

    #[test]
    fn a_run_that_wrote_to_the_store_runs_again_and_a_quiet_one_sleeps() {
        let (mut core, directory) = crate::tick_due::tests::quiet_core();
        let changes = core.store.change_counter();
        assert_eq!(wait_after(&core, changes), CEILING, "nothing was written");

        StorePort::mutate(&mut core.store, "test", "write", "seed", |_| {
            Ok((json!({}), Vec::new()))
        })
        .unwrap();
        assert_eq!(wait_after(&core, changes), Duration::ZERO);
        // The polls that rested before the write look again, and rest.
        core.poll_output().unwrap();
        assert_eq!(
            wait_after(&core, core.store.change_counter()),
            CEILING,
            "the next run finds the store as it was left"
        );
        crate::test_paths::remove_after(core, directory);
    }
}
