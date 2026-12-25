//! Every hold of the engine's Core lock while a test has stopped something the engine waits for
//! (ADR 0079), and not only the slow ones its log names. It is a part of each test program that
//! names it, for a rig whose engine starts with [`MEASURE`].
// Each program uses a part of it.
#![allow(dead_code)]

use crate::support::{Rig, wait_until};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::Write,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// Has the test engine write a line when a hold begins and one when it has ended.
pub const MEASURE: (&str, &str) = ("SOYEHT_TEST_MEASURE_COST", "1");
/// The longest one hold may last beside its own disk time: half of the shortest time the engine
/// gives anything outside it.
const CEILING: Duration = Duration::from_millis(500);
/// A full turn of the tick, as the purpose and the method of its hold.
pub const TICK: (&str, &str) = ("tick", "");

/// The hold that takes a request of `method`.
pub const fn request(method: &str) -> (&str, &str) {
    ("dispatch", method)
}

/// How often a test is run on a host that keeps standing still.
pub const TRIES: usize = 3;

/// A time the host stood still in, since the Unix epoch as the engine's log has it.
#[derive(Clone, Copy)]
pub struct Stall {
    pub from: Duration,
    pub to: Duration,
    /// How much of it.
    pub still: Duration,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    Short,
    TooLong,
    /// Too long, but not without the time the host stood still.
    HostStoodStill,
}

/// Judges a hold that ended at `ended` after `held`, `disk` of it for the disk.
pub fn judge(ended: Duration, held: Duration, disk: Duration, stalls: &[Stall]) -> Verdict {
    let beside_disk = held.saturating_sub(disk);
    if beside_disk < CEILING {
        return Verdict::Short;
    }
    let began = ended.saturating_sub(held);
    let during = |stall: &Stall| {
        let shared = stall.to.min(ended).saturating_sub(stall.from.max(began));
        shared.min(stall.still)
    };
    let still = stalls.iter().map(during).sum();
    if beside_disk.saturating_sub(still) < CEILING {
        Verdict::HostStoodStill
    } else {
        Verdict::TooLong
    }
}

/// The host stood still through a hold, so the run showed nothing.
#[derive(Debug)]
pub struct HostStoodStill(pub String);

/// Runs `test` again when the host stood still through one of its holds, at most [`TRIES`] times in
/// all. It never passes because of that.
pub fn in_a_quiet_window<T>(mut test: impl FnMut() -> Result<T, HostStoodStill>) -> T {
    let mut stalled = Vec::new();
    while stalled.len() < TRIES {
        match test() {
            Ok(shown) => return shown,
            Err(HostStoodStill(hold)) => {
                eprintln!("the host stood still through a hold: {hold}");
                stalled.push(hold);
            }
        }
    }
    panic!("the host never gave a quiet window in {TRIES} tries: {stalled:?}");
}

fn since_epoch() -> Duration {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap()
}

/// Sees when the host stands still: a thread that sleeps for a moment and writes a line beside the
/// engine's log, over and over, and notes each time that this took much longer.
struct Probe {
    watched: Arc<Mutex<Watched>>,
    ends: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

#[derive(Default)]
struct Watched {
    stalls: Vec<Stall>,
    /// When the last turn that is over began.
    until: Duration,
}

impl Probe {
    const PAUSE: Duration = Duration::from_millis(20);
    /// Less than this is how a busy host runs any thread.
    const LEAST: Duration = Duration::from_millis(50);

    fn start(mut beside_the_log: File) -> Self {
        let watched = Arc::new(Mutex::new(Watched::default()));
        let ends = Arc::new(AtomicBool::new(false));
        let (told, asked) = (Arc::clone(&watched), Arc::clone(&ends));
        let thread = thread::spawn(move || {
            while !asked.load(Ordering::Acquire) {
                let (from, began) = (since_epoch(), Instant::now());
                thread::sleep(Self::PAUSE);
                beside_the_log.write_all(b"probe\n").unwrap();
                let took = began.elapsed();
                let still = took.saturating_sub(Self::PAUSE);
                let mut watched = told.lock().unwrap();
                watched.until = from;
                if still >= Self::LEAST {
                    let to = from + took;
                    watched.stalls.push(Stall { from, to, still });
                }
            }
        });
        Self {
            watched,
            ends,
            thread: Some(thread),
        }
    }

    /// Every stall until now: one that is not over is waited for.
    fn stalls(&self) -> Vec<Stall> {
        let now = since_epoch();
        wait_until("the probe goes on", || {
            self.watched.lock().unwrap().until > now
        });
        self.watched.lock().unwrap().stalls.clone()
    }
}

impl Drop for Probe {
    fn drop(&mut self) {
        self.ends.store(true, Ordering::Release);
        // ignored: a probe that panicked made `stalls` fail already.
        let _ = self.thread.take().map(JoinHandle::join);
    }
}

/// The holds from the moment this was made.
pub struct Holds {
    log: PathBuf,
    /// The bytes the log had then.
    from: usize,
    probe: Probe,
}

#[derive(Default)]
struct Seen {
    /// The purposes of the holds that began, by their number.
    began: BTreeMap<String, String>,
    /// The lines of those that ended, by their number. Some began before.
    ended: BTreeMap<String, Value>,
}

impl Holds {
    pub fn from_now(rig: &Rig) -> Self {
        let log = rig.path.join("engine.log");
        let from = fs::read(&log).unwrap().len();
        let probe = Probe::start(File::create(rig.path.join("stall-probe")).unwrap());
        Self { log, from, probe }
    }

    fn seen(&self) -> Seen {
        let log = fs::read(&self.log).unwrap();
        let mut seen = Seen::default();
        for line in String::from_utf8_lossy(&log[self.from..]).lines() {
            // The last line may be half written; the next look has it.
            let Ok(line) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            let text = |field: &str| line[field].as_str().unwrap_or_default().to_owned();
            match line["event"].as_str() {
                Some("test.lock_taken") => {
                    seen.began.insert(text("hold"), text("purpose"));
                }
                Some("test.lock_held") => {
                    seen.ended.insert(text("hold"), line);
                }
                _ => {}
            }
        }
        seen
    }

    /// Fails for a hold longer than [`CEILING`], and gives an error for one that the host stood still
    /// through ([`judge`]). Each of `expected`, a purpose and a method, has to begin and end first, so
    /// a test cannot pass for want of the hold it is about, and then every other one that began by
    /// that time has to end.
    pub fn all_short(&self, expected: &[(&str, &str)]) -> Result<(), HostStoodStill> {
        for (purpose, method) in expected {
            wait_until(&format!("a hold of `{purpose}` for `{method}`"), || {
                let seen = self.seen();
                seen.ended.iter().any(|(hold, line)| {
                    seen.began.contains_key(hold)
                        && line["purpose"] == **purpose
                        && line["method"] == **method
                })
            });
        }
        let began = self.seen().began;
        let mut ended = BTreeMap::new();
        wait_until("every hold that began ends", || {
            ended = self.seen().ended;
            began.keys().all(|hold| ended.contains_key(hold))
        });
        let stalls = self.probe.stalls();
        let mut short = Ok(());
        for line in ended.values() {
            let time = |field: &str| {
                let micros = line[field].as_str().and_then(|text| text.parse().ok());
                Duration::from_micros(micros.unwrap_or_else(|| panic!("no {field} in {line}")))
            };
            let disk: Duration = ["sqlUs", "commitUs", "checkpointUs", "segmentUs", "fileUs"]
                .map(time)
                .iter()
                .sum();
            match judge(time("endedUs"), time("heldUs"), disk, &stalls) {
                Verdict::Short => {}
                Verdict::TooLong => panic!("a hold of the Core lock was too long: {line}"),
                Verdict::HostStoodStill => short = Err(HostStoodStill(line.to_string())),
            }
        }
        short
    }
}
