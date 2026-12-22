//! What each lap of a capture thread cost: the processor time it used, which is the product's, and
//! the time the host made it wait, for a processor or for the disk. The frame-dense headroom
//! measurement judges the product by the first and excuses a loss only by the second, so a capture
//! thread that sleeps or waits for a lock is not excused.

use soyeht_platform::{cpu::thread_time, testing::run_queue_delay};
use std::{
    cell::Cell,
    sync::Mutex,
    time::{Duration, Instant},
};

/// One round of work of a capture thread: a projected frame, or a batch of written rows.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Lap {
    pub(crate) processor: Duration,
    /// Ready to run and waiting for a processor since the lap before, the wake-up included. Zero
    /// where the system does not say, which leaves the measurement strict there.
    pub(crate) queued: Duration,
    /// Inside the file operations of the store, which wait for the disk.
    pub(crate) on_disk: Duration,
    pub(crate) flushes: usize,
}

/// The laps of one thread, in order.
#[derive(Default)]
pub(crate) struct Laps(Mutex<Vec<Lap>>);

impl Laps {
    pub(crate) fn all(&self) -> Vec<Lap> {
        self.0.lock().unwrap().clone()
    }
}

thread_local! {
    static DISK: Cell<(usize, Duration)> = const { Cell::new((0, Duration::ZERO)) };
}

/// A file operation of the calling thread, for as long as this is held.
pub(crate) struct OnDisk {
    since: Instant,
    flushes: usize,
}

impl OnDisk {
    pub(crate) fn writing() -> Self {
        Self {
            since: Instant::now(),
            flushes: 0,
        }
    }

    pub(crate) fn flushing() -> Self {
        Self {
            flushes: 1,
            ..Self::writing()
        }
    }
}

impl Drop for OnDisk {
    fn drop(&mut self) {
        let (flushes, time) = DISK.get();
        DISK.set((flushes + self.flushes, time + self.since.elapsed()));
    }
}

/// The clock of one thread, which must be the one that calls it.
pub(crate) struct LapClock {
    queue_delay: Duration,
    disk: (usize, Duration),
    processor: Duration,
}

impl LapClock {
    pub(crate) fn new() -> Self {
        Self {
            queue_delay: run_queue_delay().unwrap_or_default(),
            disk: DISK.get(),
            processor: thread_time().unwrap_or_default(),
        }
    }

    /// The work of a lap begins: the thread has something to do and is running.
    pub(crate) fn begin(&mut self) {
        self.processor = thread_time().unwrap_or_default();
    }

    pub(crate) fn end(&mut self, laps: &Laps) {
        let processor = thread_time()
            .unwrap_or_default()
            .saturating_sub(self.processor);
        let (queue_delay, disk) = (run_queue_delay().unwrap_or_default(), DISK.get());
        laps.0.lock().unwrap().push(Lap {
            processor,
            queued: queue_delay.saturating_sub(self.queue_delay),
            on_disk: disk.1 - self.disk.1,
            flushes: disk.0 - self.disk.0,
        });
        (self.queue_delay, self.disk) = (queue_delay, disk);
    }
}
