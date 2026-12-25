//! Every hold of the engine's Core lock while a test has stopped something the engine waits for
//! (ADR 0079), and not only the slow ones its log names. It is a part of each test program that
//! names it, for a rig whose engine starts with [`MEASURE`].
// Each program uses a part of it.
#![allow(dead_code)]

use crate::support::{Rig, wait_until};
use serde_json::Value;
use std::{collections::BTreeMap, fs, path::PathBuf, time::Duration};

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

/// The holds from the moment this was made.
pub struct Holds {
    log: PathBuf,
    /// The bytes the log had then.
    from: usize,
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
        Self { log, from }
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

    /// No hold was longer than [`CEILING`]. Each of `expected`, a purpose and a method, has to begin
    /// and end first, so a test cannot pass for want of the hold it is about, and then every other
    /// one that began by that time has to end.
    pub fn assert_short(&self, expected: &[(&str, &str)]) {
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
        for line in ended.values() {
            let time = |field: &str| {
                let micros = line[field].as_str().and_then(|text| text.parse().ok());
                Duration::from_micros(micros.unwrap_or_else(|| panic!("no {field} in {line}")))
            };
            let disk: Duration = ["sqlUs", "commitUs", "checkpointUs", "segmentUs", "fileUs"]
                .map(time)
                .iter()
                .sum();
            assert!(
                time("heldUs").saturating_sub(disk) < CEILING,
                "a hold of the Core lock was too long: {line}"
            );
        }
    }
}
