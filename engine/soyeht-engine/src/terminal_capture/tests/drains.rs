//! The waits of the capture measurements for the two threads behind a capture: the projection
//! worker and the recorder's writer. A hang fails them; a loaded host is given time.

use super::*;

const DRAIN_DEADLINE: Duration = Duration::from_secs(5);

pub(super) fn wait_for_projection_worker(metrics: &TestQueueMetrics) {
    let deadline = Instant::now() + load_scaled(DRAIN_DEADLINE);
    while metrics.outstanding.load(Ordering::Relaxed) != 0 {
        assert!(
            Instant::now() < deadline,
            "terminal projection worker did not drain"
        );
        thread::sleep(Duration::from_millis(2));
    }
}

pub(super) fn wait_for_processed(metrics: &TestQueueMetrics, expected: usize) {
    let deadline = Instant::now() + load_scaled(DRAIN_DEADLINE);
    while metrics.processed.load(Ordering::Acquire) < expected {
        assert!(
            Instant::now() < deadline,
            "terminal projection worker did not process the measured sample"
        );
        thread::sleep(Duration::from_millis(2));
    }
}

/// The writer flushes to the disk: its queue holds barely one pair's frames, so the next pair
/// starts only once the writer has taken them all.
pub(super) fn wait_for_recorder(metrics: &TestQueueMetrics) {
    let queue = metrics.recorder.get().unwrap();
    assert!(
        queue.wait_until_empty(load_scaled(DRAIN_DEADLINE)),
        "the observation writer did not drain"
    );
}
