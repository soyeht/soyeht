//! The threads that ask the system for the audio: one that opens the microphone's streams, one
//! that opens the loudspeaker's, and one for each open stream, which holds it and closes it.
//! WASAPI and ALSA can hold an open or a close for as long as they like, so the thread that wants
//! a stream is never the one the system holds, and closing a stream waits for nothing: not for a
//! held loudspeaker, and not for a microphone that another pane is opening.
//!
//! - A start is answered within `x-clientPolicy.voice.startDeadlineMs`. Past it the caller is told
//!   there is no device and the start is given up: a stream that is made too late is closed and
//!   never started, one that the system held while it started is closed as soon as that call
//!   returns, with nothing taken from it and nothing played, and a start that still waits for its
//!   turn never reaches the system.
//! - A device's next stream is made after its closing ones are closed.
//! - While the system holds a call past a deadline, every new start, of either device, is refused
//!   at once: nothing is queued and no thread is added. A held thread is never given up: the next
//!   start works once the system returns it.

use soyeht_platform::log::streak::KeyedStreaks;
use soyeht_protocol::client_policy::VOICE_START_DEADLINE_MS;
use soyeht_voice::AudioError;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

type Answer = Result<Option<Arc<Release>>, AudioError>;

/// How a caller waits for the answer to its start, for no longer than the limit. A test counts
/// the time itself.
type Wait =
    Box<dyn Fn(&Receiver<Answer>, Duration) -> Result<Answer, RecvTimeoutError> + Send + Sync>;

type Job = Box<dyn FnOnce() + Send>;

/// The line of this process.
static SYSTEM: LazyLock<Arc<AudioLine>> =
    LazyLock::new(|| AudioLine::new(Box::new(|answer, limit| answer.recv_timeout(limit))));

pub(crate) fn system() -> Arc<AudioLine> {
    Arc::clone(&SYSTEM)
}

/// Which of the two threads a stream belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Device {
    Microphone,
    Speaker,
}

impl Device {
    /// The device that is absent when a start says `missing`.
    fn of(missing: AudioError) -> Self {
        if missing == AudioError::NoInput {
            Self::Microphone
        } else {
            Self::Speaker
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Microphone => "microphone",
            Self::Speaker => "speaker",
        }
    }

    /// The streak of the calls that panic, apart from the one of the starts that fail.
    fn calls(self) -> &'static str {
        match self {
            Self::Microphone => "microphone calls",
            Self::Speaker => "speaker calls",
        }
    }
}

#[derive(Default)]
struct State {
    /// The opening thread is in a job.
    busy: bool,
    /// A start met its deadline while it was, and the job has not ended since.
    held: bool,
    /// Streams that were let go and are not closed yet.
    closing: usize,
    /// Streams that have a thread of their own: open or closing.
    streams: usize,
}

/// The state of both devices, by `Device`.
#[derive(Default)]
struct Devices {
    states: Mutex<[State; 2]>,
    /// Told of every stream that has closed.
    closed: Condvar,
    failures: KeyedStreaks,
}

impl Devices {
    fn of(&self) -> MutexGuard<'_, [State; 2]> {
        locked(&self.states)
    }

    /// Returns when no stream of `device` is closing.
    fn wait_closed(&self, device: Device) {
        let mut states = self.of();
        while states[device as usize].closing > 0 {
            states = self
                .closed
                .wait(states)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// Lets a stream go: its own thread closes it.
pub(crate) struct Release {
    devices: Arc<Devices>,
    device: Device,
    held_open: Mutex<Option<Sender<()>>>,
}

impl Release {
    /// The stream closes from now on. Returns at once.
    fn now(&self) {
        let Some(held_open) = locked(&self.held_open).take() else {
            return;
        };
        self.devices.of()[self.device as usize].closing += 1;
        drop(held_open);
    }
}

impl Drop for Release {
    fn drop(&mut self) {
        self.now();
    }
}

/// A stream that runs. Dropping it closes it, and does not wait. One of a start that was taken
/// back before its turn holds nothing.
pub(crate) struct OpenStream(Option<Arc<Release>>);

impl OpenStream {
    /// Closes the stream from anywhere, before the one that holds it lets go of it.
    pub(crate) fn closer(&self) -> impl FnOnce() + Send + use<> {
        let release = self.0.clone();
        move || {
            if let Some(release) = release {
                release.now();
            }
        }
    }
}

impl Drop for OpenStream {
    fn drop(&mut self) {
        if let Some(release) = &self.0 {
            release.now();
        }
    }
}

pub(crate) struct AudioLine {
    /// The queue of each opening thread, by `Device`.
    jobs: [Sender<Job>; 2],
    devices: Arc<Devices>,
    wait: Wait,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Runs one call of the system: a panic of it ends that call alone, and is logged once until a
/// start of its device works.
fn call(devices: &Devices, device: Device, job: impl FnOnce()) {
    if let Err(panic) = soyeht_platform::crash::caught(job) {
        drop(panic);
        if devices.failures.fail(device.calls(), "panic") {
            soyeht_platform::log::event("voice.audio_call_panicked", &[("device", device.name())]);
        }
    }
}

fn serve(jobs: &Receiver<Job>, devices: &Devices, device: Device) {
    for job in jobs {
        devices.of()[device as usize].busy = true;
        call(devices, device, job);
        // Logged with the state unlocked: a thread that lets a stream go takes that lock.
        let released = {
            let mut states = devices.of();
            let state = &mut states[device as usize];
            state.busy = false;
            std::mem::take(&mut state.held).then_some(state.streams)
        };
        if let Some(streams) = released {
            soyeht_platform::log::event(
                "voice.audio_released",
                &[("device", device.name()), ("streams", &streams.to_string())],
            );
        }
    }
}

/// Starts a thread of the audio, and says whether it did.
fn thread(name: String, run: impl FnOnce() + Send + 'static) -> bool {
    match std::thread::Builder::new().name(name).spawn(run) {
        // The thread ends by itself: with its queue, or with its stream.
        Ok(running) => {
            drop(running);
            true
        }
        Err(error) => {
            soyeht_platform::log::failure("voice.audio_thread_not_started", &error);
            false
        }
    }
}

/// The queue of the thread that opens the streams of `device`, which is started here.
fn opener(device: Device, devices: &Arc<Devices>) -> Sender<Job> {
    let (jobs, queued) = mpsc::channel::<Job>();
    let devices = Arc::clone(devices);
    // With no thread the queue has no reader, which every start sees.
    thread(format!("soyeht-{}", device.name()), move || {
        serve(&queued, &devices, device);
    });
    jobs
}

/// Gives `stream` a thread of its own, which closes it when it is let go.
fn keep<S: Send + 'static>(
    devices: &Arc<Devices>,
    device: Device,
    stream: S,
) -> Result<Arc<Release>, AudioError> {
    let (held_open, released) = mpsc::channel::<()>();
    let theirs = Arc::clone(devices);
    let kept = thread(format!("soyeht-{}-stream", device.name()), move || {
        // Nothing is sent: the queue ends when the stream is let go.
        while released.recv().is_ok() {}
        call(&theirs, device, move || drop(stream));
        {
            let mut states = theirs.of();
            let state = &mut states[device as usize];
            state.closing = state.closing.saturating_sub(1);
            state.streams = state.streams.saturating_sub(1);
        }
        theirs.closed.notify_all();
    });
    // With no thread the stream was dropped here, on the opening one.
    if !kept {
        return Err(AudioError::Open);
    }
    // Its thread counts itself out only after it is let go, which needs what is returned here.
    devices.of()[device as usize].streams += 1;
    Ok(Arc::new(Release {
        devices: Arc::clone(devices),
        device,
        held_open: Mutex::new(Some(held_open)),
    }))
}

impl AudioLine {
    pub(crate) fn new(wait: Wait) -> Arc<Self> {
        let devices = Arc::<Devices>::default();
        Arc::new(Self {
            jobs: [
                opener(Device::Microphone, &devices),
                opener(Device::Speaker, &devices),
            ],
            devices,
            wait,
        })
    }

    fn post(&self, device: Device, job: Job) {
        // With no thread the job is dropped, and a start sees its answer's sender gone.
        drop(self.jobs[device as usize].send(job));
    }

    /// Makes a stream with `make` and starts it with `play`, both on the opening thread of its
    /// device, and
    /// answers within the deadline. `missing` is what the caller is told when the system gives no
    /// answer. A start that is not `wanted` by the time it gets there neither opens nor plays.
    pub(crate) fn open<S: Send + 'static>(
        self: &Arc<Self>,
        missing: AudioError,
        wanted: impl Fn() -> bool + Send + 'static,
        make: impl FnOnce() -> Result<S, AudioError> + Send + 'static,
        play: impl FnOnce(&S) -> Result<(), AudioError> + Send + 'static,
    ) -> Result<OpenStream, AudioError> {
        let device = Device::of(missing);
        // The start as its opening thread runs it, told whether its caller still waits.
        let start = move |devices: &Arc<Devices>, waited_for: &dyn Fn() -> bool| {
            // One that was taken back before its turn has nothing to open.
            if !wanted() {
                return Ok(None);
            }
            make().and_then(|stream| {
                if waited_for() && wanted() {
                    play(&stream)?;
                }
                keep(devices, device, stream).map(Some)
            })
        };
        match self.ask(missing, start) {
            Ok(stream) => {
                // A start that was taken back opened nothing: it ends no streak.
                if stream.0.is_some() {
                    self.devices.failures.succeed(device.name());
                    self.devices.failures.succeed(device.calls());
                }
                Ok(stream)
            }
            Err((error, kind)) => {
                if self.devices.failures.fail(device.name(), kind) {
                    soyeht_platform::log::event(
                        "voice.audio_start_failed",
                        &[("device", device.name()), ("kind", kind)],
                    );
                }
                Err(error)
            }
        }
    }

    /// Waits for the start. A failure comes with the kind that the log line carries.
    fn ask(
        self: &Arc<Self>,
        missing: AudioError,
        start: impl FnOnce(&Arc<Devices>, &dyn Fn() -> bool) -> Answer + Send + 'static,
    ) -> Result<OpenStream, (AudioError, &'static str)> {
        let device = Device::of(missing);
        if self.devices.of().iter().any(|state| state.held) {
            return Err((missing, "held"));
        }
        let devices = Arc::clone(&self.devices);
        let given_up = Arc::new(Mutex::new(false));
        let theirs = Arc::clone(&given_up);
        let (answer, answered) = mpsc::channel();
        self.post(
            device,
            Box::new(move || {
                let waited_for = || !*locked(&theirs);
                devices.wait_closed(device);
                if !waited_for() {
                    return;
                }
                let made = start(&devices, &waited_for);
                // Held while the answer goes, so the caller cannot give up between this look and it.
                let given_up = locked(&theirs);
                if *given_up {
                    // `made` is dropped as the job ends: what came too late is closed.
                    return;
                }
                // The caller reads until it gives up, which it does under the lock held here.
                if answer.send(made).is_err() {
                    soyeht_platform::log::event("voice.audio_answer_unread", &[]);
                }
            }),
        );
        let limit = Duration::from_millis(VOICE_START_DEADLINE_MS);
        let answer = match (self.wait)(&answered, limit) {
            Ok(answer) => answer,
            // The call panicked, or there is no thread.
            Err(RecvTimeoutError::Disconnected) => Err(AudioError::Open),
            Err(RecvTimeoutError::Timeout) => {
                let mut given_up = locked(&given_up);
                match answered.try_recv() {
                    // It came between the deadline and here.
                    Ok(answer) => answer,
                    Err(TryRecvError::Empty | TryRecvError::Disconnected) => {
                        *given_up = true;
                        drop(given_up);
                        self.hold(device);
                        return Err((missing, "deadline"));
                    }
                }
            }
        };
        match answer {
            Ok(release) => Ok(OpenStream(release)),
            Err(error) => Err((error, error.kind())),
        }
    }

    /// A start met its deadline: the system has held a call of its device for at least that long.
    fn hold(&self, device: Device) {
        let mut states = self.devices.of();
        let state = &mut states[device as usize];
        if state.busy {
            state.held = true;
        }
    }
}

#[cfg(test)]
pub(crate) mod testing;
#[cfg(test)]
mod tests;
