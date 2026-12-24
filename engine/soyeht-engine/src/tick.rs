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
use soyeht_platform::{
    hold_cost::step,
    log::{self, Failure as _},
};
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
    let drafts = step("drafts", || crate::agents::draft::expire(core));
    let streams = step("streams", || core.pump_streams());
    let kept = step("keep_awake", || crate::keep_awake::observe(core));
    let pruned = if due_prune {
        step("prune", || core.store.prune()).map_err(crate::errors::storage)
    } else {
        Ok(())
    };
    let checkpointed = crate::store_checkpoint::advance(core, due_prune);
    Run {
        result: pruned
            .and(output.and(drafts).and(streams))
            .and(kept)
            .and(checkpointed),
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

    /// Notes who holds a lock on the thread that does a disk work.
    struct DiskWork(std::sync::Mutex<std::sync::mpsc::Sender<(String, Option<&'static str>)>>);

    impl crate::hooks::Hooks for DiskWork {
        fn before_disk_work(&self, work: &str) {
            let sender = self.0.lock().unwrap();
            sender
                .send((work.to_owned(), soyeht_process::forbidden()))
                .ok();
        }
    }

    fn core_that_notes_disk_work() -> (
        Shared,
        std::path::PathBuf,
        std::sync::mpsc::Receiver<(String, Option<&'static str>)>,
    ) {
        let directory =
            std::env::temp_dir().join(format!("soyeht-checkpoint-{}", uuid::Uuid::new_v4()));
        let (sender, works) = std::sync::mpsc::channel();
        let hooks = std::sync::Arc::new(DiskWork(std::sync::Mutex::new(sender)));
        let core = Core::open_with(&directory, hooks).unwrap();
        (
            std::sync::Arc::new(std::sync::Mutex::new(core)),
            directory,
            works,
        )
    }

    /// Runs the tick's part of the checkpoint until the job has ended.
    fn until_it_ends(core: &mut Core) {
        let limit = std::time::Instant::now() + Duration::from_secs(30);
        while core.background.is_active("store_checkpoint") {
            assert!(std::time::Instant::now() < limit, "the checkpoint ends");
            core.apply_background();
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn a_long_log_is_checkpointed_without_waiting_for_the_prune() {
        let (shared, directory, works) = core_that_notes_disk_work();
        let mut core = core_lock::lock(&shared, "tick").unwrap();
        // The log starts with what opening the store wrote.
        run_once(&mut core, true).result.unwrap();
        until_it_ends(&mut core);
        works.try_recv().unwrap();
        let text = "x".repeat(64 * 1024);
        let mut written = 0;
        while works.try_recv().is_err() {
            written += 1;
            assert!(written < 1_000, "the log grew and nothing copied it");
            StorePort::mutate(
                &mut core.store,
                "test",
                &written.to_string(),
                "seed",
                |_| Ok((json!({"text":text}), Vec::new())),
            )
            .unwrap();
            run_once(&mut core, false).result.unwrap();
        }
        assert!(written > 1, "one short commit is left to the prune");
        until_it_ends(&mut core);
        drop(core);
        drop(shared);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn the_prune_checkpoints_the_store_off_the_core_lock() {
        let (shared, directory, works) = core_that_notes_disk_work();
        {
            let mut core = core_lock::lock(&shared, "tick").unwrap();
            run_once(&mut core, true).result.unwrap();
            // The lock is still held here, and the checkpoint does not wait for it.
            let work = works.recv_timeout(Duration::from_secs(30)).unwrap();
            assert_eq!(work, ("store_checkpoint".to_owned(), None));
            until_it_ends(&mut core);
        }
        drop(shared);
        std::fs::remove_dir_all(directory).unwrap();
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
