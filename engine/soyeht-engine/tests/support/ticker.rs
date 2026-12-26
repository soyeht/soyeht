//! A printing shell loop in a pane and a record of when its frames reach a watcher.

use super::{Client, Rig, assertion_timeout, wait_until};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::json;
use soyeht_protocol::frame::Frame;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

/// A shell loop that prints every 20 ms in a pane, and a recorder of when each frame reached
/// a watcher.
pub struct Ticker {
    stop: Arc<AtomicBool>,
    frames: Arc<AtomicUsize>,
    recorder: thread::JoinHandle<Vec<Instant>>,
}

impl Ticker {
    /// Starts the loop in `pane` and, once it has printed, begins recording its live frames. The
    /// recorder reads blocking, so a read could not be split by a timeout: the client's read
    /// deadline is the bound for a terminal that went silent.
    pub fn start(rig: &Rig, client: &mut Client, pane: &str) -> Self {
        let command = "while :; do printf 'tick\\n'; sleep 0.02; done\n";
        client.call(
            "pane.input",
            json!({"paneId":pane,"bytes":STANDARD.encode(command),"idempotencyKey":"ticker"}),
        );
        let mut watcher = rig.client();
        let (info, replay) = watcher.tail(pane);
        let pane_ref = info["binaryPaneRef"].as_u64().unwrap();
        wait_for_the_loop(&mut watcher, pane_ref, replay);
        let stop = Arc::new(AtomicBool::new(false));
        let frames = Arc::new(AtomicUsize::new(0));
        let recorder = {
            let (stop, frames) = (Arc::clone(&stop), Arc::clone(&frames));
            thread::spawn(move || {
                let mut arrivals = Vec::new();
                while !stop.load(Ordering::SeqCst) {
                    match Frame::read_from(&mut watcher.socket).expect("the terminal went silent") {
                        Some(Frame::Terminal {
                            pane_ref: found, ..
                        }) if u64::from(found) == pane_ref => {
                            arrivals.push(Instant::now());
                            frames.fetch_add(1, Ordering::SeqCst);
                        }
                        Some(_) => {}
                        None => panic!("engine closed the watcher"),
                    }
                }
                arrivals
            })
        };
        Self {
            stop,
            frames,
            recorder,
        }
    }

    /// Proves that the engine goes on while something it started is held: `prober` is answered
    /// and the terminal shows more, again and again. An engine that waits for what is held, with
    /// the Core lock or in its tick, does neither before the hold ends, and the hold ends only
    /// after this returns. So no limit on how long an answer takes is needed to tell the two
    /// apart; the deadlines here only end a test that would hang.
    pub fn assert_flowing(&self, prober: &mut Client) {
        for _ in 0..20 {
            let seen = self.frames.load(Ordering::SeqCst);
            prober.call("engine.status", json!({}));
            wait_until("a terminal frame while the engine has work held", || {
                self.frames.load(Ordering::SeqCst) > seen
            });
        }
    }

    /// Stops recording and returns when each frame arrived. The loop prints every 20 ms, so
    /// the recorder wakes soon after the stop.
    pub fn finish(self) -> Vec<Instant> {
        self.stop.store(true, Ordering::SeqCst);
        self.recorder.join().unwrap()
    }
}

/// Reads until a line of the loop has arrived, so that what is measured afterwards starts with
/// the loop running, however long the shell took. The echo of the typed command holds `tick`
/// before a backslash, never before the end of a line.
fn wait_for_the_loop(watcher: &mut Client, pane_ref: u64, replay: Vec<Frame>) {
    let deadline = Instant::now() + assertion_timeout();
    let mut replay = replay.into_iter();
    let mut shown = Vec::new();
    while !shown.windows(6).any(|bytes| bytes == b"tick\r\n") {
        let next = replay
            .next()
            .map_or_else(|| Frame::read_from(&mut watcher.socket), |f| Ok(Some(f)));
        // The deadline is checked whatever arrived: a pane may print for ever without the line.
        match next {
            Ok(Some(frame)) if Instant::now() < deadline => {
                if let Frame::Terminal {
                    pane_ref: found,
                    bytes,
                    ..
                } = frame
                    && u64::from(found) == pane_ref
                {
                    shown.extend(bytes);
                }
            }
            end => panic!(
                "the loop never printed (read error: {:?}); the pane shows: {}",
                end.err(),
                String::from_utf8_lossy(&shown)
            ),
        }
    }
}

/// The longest stretch inside `[from, to]` with no arrival.
pub fn longest_gap(arrivals: &[Instant], from: Instant, to: Instant) -> Duration {
    let mut previous = from;
    let mut longest = Duration::ZERO;
    for arrival in arrivals
        .iter()
        .filter(|arrival| **arrival > from && **arrival <= to)
    {
        longest = longest.max(*arrival - previous);
        previous = *arrival;
    }
    longest.max(to - previous)
}
