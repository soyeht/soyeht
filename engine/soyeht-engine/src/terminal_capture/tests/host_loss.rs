//! The frames a host alone makes the capture lose: its two queues replayed with nothing but the
//! waits the host imposed on a run and the processor time of the projection, at most its budget in
//! each frame. A capture thread that sleeps or waits for a lock is not in the replay, so what it loses
//! stays above the prediction.

use super::*;
use crate::pane_observations::{OBSERVATION_QUEUE_CAPACITY, OBSERVATION_WRITE_BATCH};

/// Of the product's own time the replay counts at most the budget per frame, so a real queue fills a
/// little before the replayed one: the replay takes a queue as full one batch early.
const RAW_QUEUE: usize = PROJECTION_QUEUE_CAPACITY - OBSERVATION_WRITE_BATCH;
const ROW_QUEUE: usize = OBSERVATION_QUEUE_CAPACITY - OBSERVATION_WRITE_BATCH;

/// The delays of one run, in order: when each frame was submitted, how long each frame kept the
/// projection (its wait and its processor time: a submitting thread that woke up late sends a burst,
/// and the raw queue fills while the projection works through it), and how long the writer waited
/// in each batch.
#[derive(Default)]
pub(super) struct HostWaits {
    pub(super) submitted: Vec<Duration>,
    pub(super) projection: Vec<Duration>,
    pub(super) writer: Vec<Duration>,
}

/// The frames each queue loses in the replay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct HostLoss {
    /// Refused by the full raw queue, which stand in a gap as bytes.
    pub(super) refused: usize,
    /// Discarded by the full queue of the writer, which stand in a gap as observations.
    pub(super) discarded: usize,
}

impl HostWaits {
    pub(super) fn loss(&self) -> HostLoss {
        let (projected, refused) = self.project();
        HostLoss {
            refused,
            discarded: self.write(&projected),
        }
    }

    /// When each frame leaves the projection, and how many the full raw queue refused. Once it
    /// refuses one it refuses all, until the worker has emptied it and then been idle for its check.
    fn project(&self) -> (Vec<Duration>, usize) {
        let mut waits = self.projection.iter().copied();
        let (mut projected, mut refused): (Vec<Duration>, _) = (Vec::new(), 0);
        let mut free = Duration::ZERO;
        let mut refusing = false;
        for &submitted in &self.submitted {
            let waiting = projected.iter().rev().take_while(|at| **at > submitted);
            refusing = if refusing {
                submitted < free + FAILURE_CHECK_INTERVAL
            } else {
                waiting.count() > RAW_QUEUE
            };
            if refusing {
                refused += 1;
                continue;
            }
            free = free.max(submitted) + waits.next().unwrap_or_default();
            projected.push(free);
        }
        (projected, refused)
    }

    /// How many projected frames the writer's queue discards. A full queue becomes one gap with the
    /// frame that found it full, and the gap grows until the writer takes it.
    fn write(&self, projected: &[Duration]) -> usize {
        let mut waits = self.writer.iter().copied();
        let (mut queued, mut lost) = (0, 0);
        let (mut free, mut due) = (Duration::ZERO, None);
        for &arrived in projected {
            while let Some(start) = due.map(|due| free.max(due)).filter(|at| *at <= arrived) {
                queued = usize::saturating_sub(queued, OBSERVATION_WRITE_BATCH);
                free = start + waits.next().unwrap_or_default();
                due = (queued >= OBSERVATION_WRITE_BATCH).then_some(start);
            }
            let in_gap = due.is_some() && queued == 0;
            if in_gap {
                lost += 1;
            } else if queued == ROW_QUEUE {
                lost += queued + 1;
                (queued, due) = (0, Some(arrived));
            } else {
                queued += 1;
                if queued == OBSERVATION_WRITE_BATCH {
                    due = Some(arrived);
                }
            }
        }
        lost
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn waits(projection: &[u64], writer: &[u64]) -> HostWaits {
        let all = |waits: &[u64]| waits.iter().copied().map(Duration::from_millis).collect();
        HostWaits {
            submitted: (0..400)
                .map(|frame| Duration::from_millis(frame * 5))
                .collect(),
            projection: all(projection),
            writer: all(writer),
        }
    }

    #[test]
    fn waits_the_queues_absorb_lose_nothing() {
        for quiet in [
            waits(&[], &[]),
            waits(&[100], &[]),
            waits(&[4; 400], &[40; 50]),
            waits(&[], &[100]),
        ] {
            assert_eq!((quiet.loss().refused, quiet.loss().discarded), (0, 0));
        }
    }

    #[test]
    fn a_long_wait_for_a_processor_loses_what_the_raw_queue_refuses() {
        // The run that lost 48 frames waited 325 ms.
        let lost = waits(&[325], &[]).loss();
        assert!((48..=80).contains(&lost.refused), "{lost:?}");
    }

    #[test]
    fn a_disk_slower_than_the_frames_loses_whole_queues_of_the_writer_only() {
        // The run that lost 101 frames in three gaps wrote its batches in 45 to 82 ms.
        let slow = waits(&[], &[55; 50]).loss();
        assert!((80..=200).contains(&slow.discarded), "{slow:?}");
        // One stall loses the queue it filled and what came until it ended.
        let stall = waits(&[], &[300]).loss();
        assert!((52..=70).contains(&stall.discarded), "{stall:?}");
        assert_eq!((slow.refused, stall.refused), (0, 0));
    }

    #[test]
    fn a_burst_after_a_wait_can_fill_the_queue_of_a_writer_that_is_busy() {
        assert_eq!(waits(&[], &[90]).loss().discarded, 0);
        let burst = waits(&[0, 0, 0, 0, 0, 0, 0, 0, 0, 110], &[90, 90, 90]).loss();
        assert!(burst.discarded > 0);
    }
}
