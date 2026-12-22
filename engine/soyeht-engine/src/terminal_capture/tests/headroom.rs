//! The judgement of the frame-dense measurement: what it asserts on any host, and how much of the
//! capture a host that made it wait may cost.

use super::*;
use crate::stage_laps::Lap;
use host_loss::{HostLoss, HostWaits};

pub(super) const FRAME_DENSE_INTERVAL: Duration = Duration::from_millis(5);
pub(super) const FRAME_DENSE_OBSERVATIONS: usize = 400;
const COVERAGE_FLOOR_BASIS_POINTS: u64 = 9_500;
/// The same five percent in frames.
const FRAMES_TO_SPARE: usize = FRAME_DENSE_OBSERVATIONS / 20;

/// The processor time one frame may cost each capture thread, a fifth of what the 200 Hz rate
/// leaves it. An unoptimized build on the Linux gate host projects a frame in 0.3 to 0.54 ms and
/// writes one in 0.13 to 0.2 ms, and on a Mac in about 0.13 ms each.
const PROCESSOR_BUDGET: Duration = FRAME_DENSE_INTERVAL.checked_div(5).unwrap();

/// The writer takes eight rows at a time; a batch that the deadline closed early is smaller.
const ROWS_PER_FLUSH_FLOOR: usize = 4;

/// What one run of the measurement recorded.
pub(super) struct FrameDenseRun {
    pub(super) span: Duration,
    pub(super) submitted: Vec<Duration>,
    pub(super) peak_outstanding: usize,
    pub(super) observations: usize,
    pub(super) gaps: usize,
    pub(super) dropped_observations: u64,
    pub(super) dropped_bytes: u64,
    pub(super) frame_bytes: usize,
    pub(super) coverage_basis_points: u64,
    pub(super) projection: Vec<Lap>,
    pub(super) writer: Vec<Lap>,
}

fn processor_per_frame(laps: &[Lap], frames: usize) -> Duration {
    laps.iter().map(|lap| lap.processor).sum::<Duration>() / u32::try_from(frames.max(1)).unwrap()
}

impl FrameDenseRun {
    /// The frames the host alone made this run lose: a wait for a processor for both threads, and
    /// for the disk for the writer. A thread that sleeps or waits for a lock is the product's fault
    /// and is not in here. The time inside the store's file operations always counts as the host's;
    /// what bounds it is the writer's processor budget and its count of flushes. The processor time
    /// of the projection counts up to the budget in each frame: the budget itself holds only the mean,
    /// which one frame of 250 ms stays under.
    fn loss_to_the_host(&self) -> HostLoss {
        HostWaits {
            submitted: self.submitted.clone(),
            projection: self
                .projection
                .iter()
                .map(|lap| lap.queued + lap.processor.min(PROCESSOR_BUDGET))
                .collect(),
            writer: self
                .writer
                .iter()
                .map(|lap| lap.on_disk.max(lap.queued))
                .collect(),
        }
        .loss()
    }

    /// What the run breaks, or nothing.
    pub(super) fn verdict(&self) -> std::result::Result<(), String> {
        let projection_cost = processor_per_frame(&self.projection, self.projection.len());
        let writer_cost = processor_per_frame(&self.writer, self.observations);
        let flushes = self.writer.iter().map(|lap| lap.flushes).sum::<usize>();
        let host = self.loss_to_the_host();
        let host_lost = host.refused + host.discarded;
        let floor = COVERAGE_FLOOR_BASIS_POINTS
            .saturating_sub((host_lost * 10_000 / FRAME_DENSE_OBSERVATIONS) as u64);
        let refused = self.dropped_bytes / self.frame_bytes as u64;
        eprintln!(
            "capture headroom submitted_bytes={} submission_wall_ms={} observations={} gaps={} dropped_observations={} dropped_bytes={} peak_outstanding={} time_coverage_basis_points={} coverage_floor_basis_points={floor} host_lost_frames={host_lost} projection_us_per_frame={} writer_us_per_frame={} flushes={flushes}",
            self.frame_bytes * FRAME_DENSE_OBSERVATIONS,
            self.span.as_millis(),
            self.observations,
            self.gaps,
            self.dropped_observations,
            self.dropped_bytes,
            self.peak_outstanding,
            self.coverage_basis_points,
            projection_cost.as_micros(),
            writer_cost.as_micros(),
        );
        let ensure = |holds: bool, broken: String| if holds { Ok(()) } else { Err(broken) };
        ensure(
            // A full queue, the frame in the worker's hands and the one that is refused.
            self.peak_outstanding <= PROJECTION_QUEUE_CAPACITY + 2,
            format!("the raw queue held {} frames", self.peak_outstanding),
        )?;
        let dropped = self.dropped_observations + refused;
        ensure(
            self.observations as u64 + dropped == FRAME_DENSE_OBSERVATIONS as u64
                && self.dropped_bytes.is_multiple_of(self.frame_bytes as u64)
                && (self.gaps == 0) == (dropped == 0),
            "a frame is neither recorded nor counted in a gap".into(),
        )?;
        ensure(
            projection_cost <= PROCESSOR_BUDGET && writer_cost <= PROCESSOR_BUDGET,
            format!(
                "a frame costs too much processor time: {projection_cost:?} to project, {writer_cost:?} to write, budget {PROCESSOR_BUDGET:?}"
            ),
        )?;
        ensure(
            flushes.saturating_sub(self.gaps) * ROWS_PER_FLUSH_FLOOR
                <= self.observations + FRAMES_TO_SPARE,
            format!("the writer no longer writes in batches: {flushes} flushes"),
        )?;
        ensure(
            refused <= (host.refused + FRAMES_TO_SPARE) as u64,
            format!(
                "the projection fell behind: the raw queue refused {refused} frames, of which the host explains {}",
                host.refused
            ),
        )?;
        ensure(
            self.coverage_basis_points >= floor,
            format!(
                "the coverage fell below the floor of {floor} basis points, with {host_lost} frames lost to the host"
            ),
        )
    }
}

fn lap(processor_us: u64, queued_ms: u64, on_disk_ms: u64) -> Lap {
    Lap {
        processor: Duration::from_micros(processor_us),
        queued: Duration::from_millis(queued_ms),
        on_disk: Duration::from_millis(on_disk_ms),
        flushes: usize::from(on_disk_ms > 0),
    }
}

/// A run without a loss, on a host that made nothing wait.
fn quiet_run() -> FrameDenseRun {
    FrameDenseRun {
        span: Duration::from_millis(1_995),
        submitted: (0..FRAME_DENSE_OBSERVATIONS)
            .map(|frame| FRAME_DENSE_INTERVAL * u32::try_from(frame).unwrap())
            .collect(),
        peak_outstanding: 1,
        observations: FRAME_DENSE_OBSERVATIONS,
        gaps: 0,
        dropped_observations: 0,
        dropped_bytes: 0,
        frame_bytes: 19,
        coverage_basis_points: 10_000,
        projection: vec![lap(400, 0, 0); FRAME_DENSE_OBSERVATIONS],
        writer: vec![lap(1_200, 0, 5); 50],
    }
}

/// The totals of the run that lost 48 frames when its worker waited 325 ms for a processor.
fn starved_run() -> FrameDenseRun {
    let mut run = FrameDenseRun {
        peak_outstanding: 33,
        observations: 352,
        gaps: 1,
        dropped_bytes: 912,
        coverage_basis_points: 8_822,
        ..quiet_run()
    };
    run.projection.truncate(352);
    run.projection[100].queued = Duration::from_millis(325);
    run
}

/// A fixture, not a recorded run: a disk that takes 60 ms for each batch, against the 40 ms its
/// frames last. The replay gives the disk 167 frames, and the run lost 135.
fn slow_disk_run() -> FrameDenseRun {
    FrameDenseRun {
        observations: 265,
        gaps: 3,
        dropped_observations: 135,
        coverage_basis_points: 6_600,
        writer: vec![lap(1_200, 0, 60); 37],
        ..quiet_run()
    }
}

/// A fixture: the submitting thread waited 275 ms for a processor and then sent 56 frames at once.
/// The raw queue took 33 of them and refused the rest, and those that came until it was idle.
fn burst_run() -> FrameDenseRun {
    let mut run = FrameDenseRun {
        peak_outstanding: 34,
        observations: 365,
        gaps: 1,
        dropped_bytes: 35 * 19,
        coverage_basis_points: 9_650,
        ..quiet_run()
    };
    run.projection.truncate(365);
    let woke = run.submitted[155];
    run.submitted[100..155].fill(woke);
    run
}

fn broken(run: &FrameDenseRun) -> String {
    run.verdict().unwrap_err()
}

#[test]
fn a_loss_the_host_caused_passes_and_the_same_loss_on_a_quiet_host_fails() {
    for run in [quiet_run(), starved_run(), slow_disk_run(), burst_run()] {
        assert_eq!(run.verdict(), Ok(()));
    }
    assert_eq!(slow_disk_run().loss_to_the_host().discarded, 167);
    let quiet = quiet_run();
    let unexplained = FrameDenseRun {
        projection: quiet.projection.clone(),
        ..starved_run()
    };
    assert!(broken(&unexplained).contains("the projection fell behind"));
    // The same frames refused with no burst before them.
    let unexplained = FrameDenseRun {
        submitted: quiet.submitted.clone(),
        ..burst_run()
    };
    assert!(broken(&unexplained).contains("the projection fell behind"));
    // The writer slept or waited for a lock, which its laps on the disk do not show.
    let unexplained = FrameDenseRun {
        writer: vec![lap(1_200, 0, 5); 37],
        ..slow_disk_run()
    };
    assert!(broken(&unexplained).contains("below the floor"));
}

#[test]
fn a_broken_capture_fails_on_a_loaded_host_too() {
    for host in [quiet_run, starved_run, slow_disk_run, burst_run] {
        let mut slow = host();
        for lap in &mut slow.projection {
            lap.processor *= 10;
        }
        assert!(broken(&slow).contains("processor time"));
        let mut unbatched = host();
        for lap in &mut unbatched.writer {
            lap.flushes *= 8;
        }
        assert!(broken(&unbatched).contains("no longer writes in batches"));
        let mut silent = host();
        silent.observations -= 1;
        assert!(broken(&silent).contains("neither recorded nor counted"));
        let mut unbounded = host();
        unbounded.peak_outstanding = PROJECTION_QUEUE_CAPACITY + 3;
        assert!(broken(&unbounded).contains("the raw queue held"));
    }
    // A slow disk does not explain what the raw queue refused.
    let behind = FrameDenseRun {
        dropped_observations: 35,
        dropped_bytes: 1_900,
        ..slow_disk_run()
    };
    assert!(broken(&behind).contains("the projection fell behind"));
    // One frame that took 250 ms of processor time, on a quiet host. The mean stays under the budget.
    let mut stalled = FrameDenseRun {
        peak_outstanding: 34,
        observations: 372,
        gaps: 1,
        dropped_bytes: 28 * 19,
        coverage_basis_points: 9_300,
        projection: vec![lap(130, 0, 0); 372],
        ..quiet_run()
    };
    stalled.projection[100].processor = Duration::from_millis(250);
    assert!(broken(&stalled).contains("the projection fell behind"));
}
