//! Writes the output of the terminal panes to their segment files, off the Core lock (ADR 0095).
//!
//! The screen of a pane takes the output in memory and queues it (`screen::Recorder`). One write at a
//! time, for all the panes, takes all that a pane has queued; what arrives meanwhile is that pane's
//! next one. So the order is the queue's, whatever the disk does, a pane with nothing to write costs
//! nothing, and a disk that stands still holds one thread, which is not one of the shared workers
//! that read the output of the other panes. The flush and the acknowledgement follow a write that
//! was taken in (`terminal_drain`), so the supervisor holds the output until it is safe.
//!
//! A write that fails is made again after the pause of every failed job, for as long as it takes:
//! its output stays in memory, is shown, and is not acknowledged. When the memory of the screen is
//! full of it the pane is not read any more (`Screen::has_room`), and the supervisor keeps the rest.

use crate::{
    core::Core,
    core_lock::{self, Shared},
    errors::{self, Result},
    offload::BACKGROUND_RETRY_AFTER,
    screen::Recorder,
    tick_due::Next,
};
use soyeht_platform::log;
use soyeht_store::segments::Append;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::{Duration, Instant},
};

/// The longest the output of a pane that closed is tried to be written: its process is gone and
/// nobody else holds it.
const CLOSED_WAIT: Duration = Duration::from_secs(30);
/// The longest an engine that stops waits for the disk. What is not written by then was not
/// acknowledged: the supervisor holds it for the next engine.
const STOP_WAIT: Duration = Duration::from_secs(2);

/// The panes with output to write.
#[derive(Default)]
pub(crate) struct Writes {
    owed: BTreeSet<String>,
    /// The pane written last: the next one in order comes after it, so each has its turn.
    last: String,
    /// Panes that closed with output still to write, and until when it is tried.
    closed: BTreeMap<String, (Recorder, Instant)>,
}

/// What the keys of the write jobs start with. Each pane has its own, for its failures.
const WRITE_JOBS: &str = "pane.write:";

/// What is written for the pane `id`, open or closed.
fn recorder<'a>(core: &'a mut Core, id: &str) -> Option<&'a mut Recorder> {
    if writes(core).closed.contains_key(id) {
        let (recorder, _) = writes(core).closed.get_mut(id)?;
        return Some(recorder);
    }
    core.panes.get_mut(id)?.screen.recorder()
}

/// Notes that the pane `id` has output to write, and starts the write when none is on its way.
pub(crate) fn owe(core: &mut Core, id: &str) {
    writes(core).owed.insert(id.to_owned());
    start_next(core);
}

/// Starts the write of the next pane that has one to make, unless a write is on its way.
fn start_next(core: &mut Core) {
    if core.background.any_under(WRITE_JOBS) {
        return;
    }
    let Writes { owed, last, .. } = writes(core);
    let (before, after): (Vec<_>, Vec<_>) = owed.iter().cloned().partition(|id| id <= last);
    for id in after.into_iter().chain(before) {
        if !recorder(core, &id).is_some_and(|recorder| recorder.has_waiting()) {
            writes(core).owed.remove(&id);
        } else if core.background.accepts(&write_job(&id)) {
            return start(core, &id);
        }
    }
}

fn writes(core: &mut Core) -> &mut Writes {
    &mut core.tick_state_mut().terminal_writes
}

fn write_job(pane_id: &str) -> String {
    format!("{WRITE_JOBS}{pane_id}")
}

fn start(core: &mut Core, id: &str) {
    let Some(prepared) = recorder(core, id).map(Recorder::prepare_write) else {
        return;
    };
    writes(core).last = id.to_owned();
    let job = write_job(id);
    core.background.run_alone(&job);
    let hooks = Arc::clone(&core.hooks);
    let (pane, applying) = (id.to_owned(), id.to_owned());
    let started = core.spawn_background(
        job,
        move || {
            let append = prepared?;
            hooks.before_segment_write(&pane)?;
            append.write().map_err(errors::storage)?;
            Ok(append)
        },
        move |core, written| finish(core, &applying, &written?),
    );
    // The output waits in memory, and the write is made again. The failure is logged where the job
    // was settled, once per kind.
    drop(started);
}

/// Takes in a write that ended, and has what it wrote flushed and acknowledged.
fn finish(core: &mut Core, id: &str, append: &Append) -> Result<()> {
    if let Some(recorder) = recorder(core, id) {
        recorder.finish_write(append)?;
    }
    // The write is done whatever comes of this: it is not one to make again.
    let asked = acknowledge(core, id);
    core.background.report("pane.acknowledge", &asked);
    Ok(())
}

/// Has what is written for the pane `id` flushed and acknowledged, when it has a process to tell.
pub(crate) fn acknowledge(core: &mut Core, id: &str) -> Result<()> {
    if core.ptyd.is_some()
        && let Some(instance_id) = core
            .panes
            .get(id)
            .filter(|pane| !pane.stored.closed)
            .and_then(|pane| pane.stored.instance_id.clone())
    {
        core.acknowledge_when_durable(id, &instance_id)?;
    }
    Ok(())
}

/// Keeps what a pane that closed still has to write, until it is written or its time is over.
pub(crate) fn finish_closed(core: &mut Core, id: &str, left: Recorder) {
    let until = Instant::now() + CLOSED_WAIT;
    writes(core).closed.insert(id.to_owned(), (left, until));
    owe(core, id);
}

/// The tick's part: the next write, and the end of the wait for a pane that closed.
pub(crate) fn advance(core: &mut Core) -> Result<()> {
    if writes(core).owed.is_empty() && writes(core).closed.is_empty() {
        return Ok(());
    }
    start_next(core);
    let (now, mut lost) = (Instant::now(), 0);
    let Writes { owed, closed, .. } = writes(core);
    closed.retain(|id, (_, until)| {
        let late = *until <= now;
        lost += usize::from(late && owed.remove(id));
        !late && owed.contains(id)
    });
    if lost > 0 {
        report_unwritten("closed", lost);
    }
    Ok(())
}

/// When the tick must start a write: a job that ended raises it, so only one that failed, and waits
/// to be made again, has a deadline.
pub(crate) fn due(writes: &Writes, next: &mut Next) {
    if !writes.owed.is_empty() {
        next.within(BACKGROUND_RETRY_AFTER);
    }
}

/// Writes what the panes have queued before the engine ends, for as long as [`STOP_WAIT`].
pub(crate) async fn finish_before_exit(core: &Shared) {
    let ends = tokio::time::Instant::now() + STOP_WAIT;
    loop {
        // These are turns of the tick, which is over: a hold of any other name raises the signal that
        // is waited for below.
        let left = core_lock::with(core, "tick", |core| {
            core.apply_background();
            advance(core)?;
            Ok((writes(core).owed.len(), core.background.kicker()))
        })
        .await;
        let (left, ended) = match left {
            Ok((0, _)) => return,
            Ok(waiting) => waiting,
            Err(error) => {
                log::failure("engine.terminal_writes_not_finished", &error);
                return;
            }
        };
        // A signal that was raised before is there at once, whatever the time is.
        let raised = tokio::time::timeout_at(ends, ended.notified()).await;
        if raised.is_err() || tokio::time::Instant::now() >= ends {
            report_unwritten("stopping", left);
            return;
        }
    }
}

/// Says that `panes` panes have output that did not reach the disk in time.
fn report_unwritten(when: &str, panes: usize) {
    log::event(
        "engine.terminal_output_not_written",
        &[("when", when), ("panes", &panes.to_string())],
    );
}

#[cfg(test)]
mod tests;
