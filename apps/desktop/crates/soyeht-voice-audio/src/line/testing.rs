//! A line for tests: its deadline passes when the test says so, and its calls wait for the test.

use super::*;
use soyeht_platform::testing::load_scaled;
use std::sync::OnceLock;

/// How long a test waits, on the real clock, for something that must happen.
pub(crate) fn patience() -> Duration {
    load_scaled(Duration::from_secs(10))
}

/// Waits until `condition` holds.
#[track_caller]
pub(crate) fn eventually(condition: impl Fn() -> bool) {
    let end = std::time::Instant::now() + patience();
    while !condition() {
        assert!(std::time::Instant::now() < end, "it never held");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// One start that waits for its answer: who waits, for how long at most, and the deadline,
/// which passes when `expire` is used.
pub(crate) struct Asked {
    pub(crate) thread: String,
    pub(crate) limit: Duration,
    expire: Sender<()>,
}

impl Asked {
    pub(crate) fn expire(&self) {
        self.expire.send(()).unwrap();
    }
}

/// The starts of the line that have begun to wait, in order.
pub(crate) struct Clock(Receiver<Asked>);

impl Clock {
    pub(crate) fn next(&self) -> Asked {
        self.0.recv_timeout(patience()).expect("a start that waits")
    }

    pub(crate) fn none(&self) -> bool {
        self.0.try_recv().is_err()
    }
}

pub(crate) fn line() -> (Arc<AudioLine>, Clock) {
    let (asked, asks) = mpsc::channel();
    let line = AudioLine::new(Box::new(move |answer, limit| {
        let (expire, expired) = mpsc::channel();
        let thread = std::thread::current().name().unwrap_or("").to_owned();
        drop(asked.send(Asked {
            thread,
            limit,
            expire,
        }));
        // A test that has let go of the `Asked` leaves the start with the real answer alone, and
        // fails instead of hanging when that never comes.
        let end = std::time::Instant::now() + patience();
        loop {
            assert!(
                std::time::Instant::now() < end,
                "neither an answer nor the test's deadline"
            );
            if expired.try_recv().is_ok() {
                return Err(RecvTimeoutError::Timeout);
            }
            match answer.recv_timeout(Duration::from_millis(1)) {
                Err(RecvTimeoutError::Timeout) => {}
                other => return other,
            }
        }
    }));
    (line, Clock(asks))
}

/// A line whose deadline passes just after the answer has been given, which a real clock can
/// do at any time.
pub(crate) fn line_that_is_late_to_look() -> Arc<AudioLine> {
    let own: Arc<OnceLock<Arc<AudioLine>>> = Arc::default();
    let seen = Arc::clone(&own);
    let line = AudioLine::new(Box::new(move |_, _| {
        // The line does one job at a time: this one runs after the start has answered.
        let (done, after) = mpsc::channel();
        if let Some(line) = seen.get() {
            line.post(Device::Microphone, settled(line, Device::Microphone, done));
        }
        after.recv_timeout(patience()).ok();
        Err(RecvTimeoutError::Timeout)
    }));
    drop(own.set(Arc::clone(&line)));
    line
}

/// A job that says so once nothing of its device is closing.
fn settled(line: &AudioLine, device: Device, done: Sender<()>) -> Job {
    let devices = Arc::clone(&line.devices);
    Box::new(move || {
        devices.wait_closed(device);
        done.send(()).ok();
    })
}

/// The streams of both devices that have a thread of their own, as the line counts them.
pub(crate) fn streams(line: &AudioLine) -> usize {
    let states = line.devices.of();
    states.iter().map(|state| state.streams).sum()
}

/// Returns when the line has nothing left of what was asked of it so far.
pub(crate) fn idle(line: &AudioLine) {
    for device in [Device::Microphone, Device::Speaker] {
        let (done, after) = mpsc::channel();
        line.post(device, settled(line, device, done));
        after.recv_timeout(patience()).expect("an idle line");
    }
}

/// The test's end of a call of the system that is held.
pub(crate) struct Hold {
    entered: Receiver<()>,
    release: Sender<()>,
}

impl Hold {
    /// Waits until the call is inside the system.
    pub(crate) fn entered(&self) {
        self.entered.recv_timeout(patience()).expect("the call");
    }

    pub(crate) fn release(&self) {
        self.release.send(()).ok();
    }
}

/// The call's end: `wait` returns when the test releases it or lets go of its `Hold`, and after a
/// long while at most, so that a test that would wait on it for ever fails instead.
pub(crate) struct Held {
    entered: Sender<()>,
    release: Receiver<()>,
}

impl Held {
    pub(crate) fn wait(self) {
        self.entered.send(()).ok();
        self.release.recv_timeout(patience() * 6).ok();
    }
}

pub(crate) fn hold() -> (Hold, Held) {
    let (entered, was_entered) = mpsc::channel();
    let (release, released) = mpsc::channel();
    (
        Hold {
            entered: was_entered,
            release,
        },
        Held {
            entered,
            release: released,
        },
    )
}

/// What the calls of a fake device did, in order.
#[derive(Clone, Default)]
pub(crate) struct Calls(Arc<Mutex<Vec<String>>>);

impl Calls {
    pub(crate) fn note(&self, call: &str) {
        locked(&self.0).push(call.to_owned());
    }

    pub(crate) fn all(&self) -> Vec<String> {
        locked(&self.0).clone()
    }

    pub(crate) fn count(&self, call: &str) -> usize {
        locked(&self.0).iter().filter(|done| *done == call).count()
    }
}

/// The threads that the streams of a test were made on.
#[derive(Default)]
pub(crate) struct Threads(Arc<Mutex<Vec<std::thread::ThreadId>>>);

impl Threads {
    pub(crate) fn open(
        &self,
        line: &Arc<AudioLine>,
        missing: AudioError,
    ) -> Result<OpenStream, AudioError> {
        let seen = Arc::clone(&self.0);
        let note = move || {
            locked(&seen).push(std::thread::current().id());
            Ok(())
        };
        line.open(missing, || true, note, |_| Ok(()))
    }

    /// Each thread once.
    pub(crate) fn seen(&self) -> Vec<std::thread::ThreadId> {
        let mut seen = Vec::new();
        for thread in locked(&self.0).iter() {
            if !seen.contains(thread) {
                seen.push(*thread);
            }
        }
        seen
    }
}

/// A stream of no device: it notes what is done with it, and its close can be held.
pub(crate) struct FakeStream {
    name: &'static str,
    calls: Calls,
    close: Option<Held>,
    on_close: Option<Box<dyn FnOnce() + Send>>,
}

impl FakeStream {
    pub(crate) fn new(name: &'static str, calls: &Calls) -> Self {
        Self {
            name,
            calls: calls.clone(),
            close: None,
            on_close: None,
        }
    }

    pub(crate) fn holding_its_close(mut self, held: Option<Held>) -> Self {
        self.close = held;
        self
    }

    pub(crate) fn on_close(mut self, said: impl FnOnce() + Send + 'static) -> Self {
        self.on_close = Some(Box::new(said));
        self
    }
}

impl Drop for FakeStream {
    fn drop(&mut self) {
        self.calls.note(&format!("close {}", self.name));
        if let Some(held) = self.close.take() {
            held.wait();
        }
        if let Some(said) = self.on_close.take() {
            said();
        }
    }
}

/// Opens a fake stream called `name`, its open held when `held` is there.
pub(crate) fn open_fake(
    line: &Arc<AudioLine>,
    missing: AudioError,
    name: &'static str,
    calls: &Calls,
    held: Option<Held>,
) -> Result<OpenStream, AudioError> {
    let (made, played) = (calls.clone(), calls.clone());
    line.open(
        missing,
        || true,
        move || {
            made.note(&format!("make {name}"));
            if let Some(held) = held {
                held.wait();
            }
            Ok(FakeStream::new(name, &made))
        },
        move |_| {
            played.note(&format!("play {name}"));
            Ok(())
        },
    )
}
