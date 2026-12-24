//! The checkpoint of the store's log: once a minute with the prune, and sooner when the log has grown
//! long. It flushes the database file, so it runs off the Core lock (ADR 0079);
//! `soyeht_store::checkpoint` says what it does.

use crate::{
    core::Core,
    errors::{self, Result},
    streak::{Streak, first_failure, recovered},
};
use soyeht_platform::log::Line;
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// The job, and what the test hook is told at its disk work.
const JOB: &str = "store_checkpoint";
/// A checkpoint that takes this long says that the disk is slow.
const SLOW: Duration = Duration::from_secs(1);

static SLOW_ONES: Mutex<Streak> = Mutex::new(Streak::once());

/// Starts the checkpoint when it is time (`due`) or the log is long. While the last one still runs,
/// or has just failed, this one is left out: the log stays bounded by the checkpoint inside a commit.
/// A failure is logged as any job's is, by its kind and once.
pub(crate) fn advance(core: &mut Core, due: bool) -> Result<()> {
    if !core.background.accepts(JOB) {
        return Ok(());
    }
    if !due && !core.store.checkpoint_due().map_err(errors::storage)? {
        return Ok(());
    }
    let (hooks, checkpoint) = (Arc::clone(&core.hooks), core.store.checkpoint());
    core.background.run_alone(JOB);
    core.spawn_background(
        JOB.into(),
        move || {
            hooks.before_disk_work(JOB);
            let started = Instant::now();
            checkpoint.run().map_err(errors::storage)?;
            Ok(started.elapsed())
        },
        |_, took| {
            if let Some(line) = slow_line(&SLOW_ONES, took?) {
                line.emit();
            }
            Ok(())
        },
    )
}

/// The line for a checkpoint that took `took`: the first slow one after a fast one has it.
fn slow_line(slow_ones: &Mutex<Streak>, took: Duration) -> Option<Line> {
    if took < SLOW {
        recovered(slow_ones);
        return None;
    }
    first_failure(slow_ones, "slow")
        .then(|| Line::new("engine.store_checkpoint_slow").field("tookMs", took.as_millis()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_disk_is_said_once_until_a_checkpoint_is_fast_again() {
        let slow_ones = Mutex::new(Streak::once());
        let mut line = |ms| slow_line(&slow_ones, Duration::from_millis(ms)).map(|l| l.json());
        assert_eq!(line(999), None);
        let said = line(1_500).unwrap();
        assert!(said.contains(r#""tookMs":"1500""#), "{said}");
        assert_eq!(line(9_000), None);
        assert_eq!(line(10), None);
        assert!(line(1_000).is_some());
    }
}
