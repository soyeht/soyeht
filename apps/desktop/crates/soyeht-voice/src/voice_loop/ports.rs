//! What the voice loop runs on and what it calls: the microphone, the speaker, the recognizer and
//! the voice. The loop owns the rules of when to listen, speak or give way (the turn machine);
//! these seams own the rest. A client with no recognizer or voice of its own (slice 8b of ADR 0166
//! provides them) builds the loop from the two traits below, and tests build it from fakes.

use crate::guidance::Help;
use crate::heard::WordTiming;
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

/// Why the audio could not start or went away. The texts are fixed: they carry no path and no
/// message of the system.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioError {
    /// This system has no audio the app can use.
    Unsupported,
    /// There is no microphone.
    NoInput,
    /// There is no loudspeaker.
    NoOutput,
    /// The system does not let the app use the device (the privacy setting of Windows, the audio
    /// group of a Linux account).
    Denied,
    /// The device refused to open with a format the app can read.
    Open,
    /// The device stopped while it ran.
    Stream,
}

impl AudioError {
    /// What the person can do about it, when there is something.
    pub fn help(self) -> Option<Help> {
        match self {
            Self::NoInput => Some(Help::NoMicrophone),
            Self::Denied => Some(Help::MicrophoneDenied),
            _ => None,
        }
    }

    /// The name that a log line carries.
    pub fn kind(self) -> &'static str {
        match self {
            Self::Unsupported => "unsupported",
            Self::NoInput => "no_input",
            Self::NoOutput => "no_output",
            Self::Denied => "denied",
            Self::Open => "open",
            Self::Stream => "stream",
        }
    }
}

impl fmt::Display for AudioError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(help) = self.help() {
            return help.fmt(formatter);
        }
        formatter.write_str(match self {
            Self::Unsupported => "This system has no audio that Soyeht can use.",
            Self::NoOutput => "There is no loudspeaker.",
            Self::Open => "The audio device could not be opened.",
            Self::Stream => "The audio device stopped.",
            Self::NoInput | Self::Denied => "",
        })
    }
}

impl std::error::Error for AudioError {}

/// Takes a microphone back from any thread. A Stop reaches it without the loop, which may be
/// waiting on another device.
#[derive(Clone, Default)]
pub struct Cutoff(Arc<Cut>);

/// How a microphone is closed, as it registered it.
type Close = Box<dyn FnOnce() + Send>;

#[derive(Default)]
struct Cut {
    done: AtomicBool,
    close: Mutex<Option<Close>>,
}

impl Cutoff {
    /// The microphone is not wanted from now on. Returns at once.
    pub fn cut(&self) {
        let close = {
            let mut close = self.0.close.lock().unwrap_or_else(PoisonError::into_inner);
            self.0.done.store(true, Ordering::Release);
            close.take()
        };
        if let Some(close) = close {
            close();
        }
    }

    pub fn is_cut(&self) -> bool {
        self.0.done.load(Ordering::Acquire)
    }

    /// `close` runs when the microphone is cut, and at once when it already was. It must not wait.
    pub fn on_cut(&self, close: impl FnOnce() + Send + 'static) {
        let mut held = self.0.close.lock().unwrap_or_else(PoisonError::into_inner);
        if self.is_cut() {
            drop(held);
            close();
        } else {
            *held = Some(Box::new(close));
        }
    }
}

/// Where the microphone puts what it hears, from its own thread.
#[derive(Clone)]
pub struct MicSink {
    cutoff: Cutoff,
    samples: Arc<dyn Fn(Vec<f32>) + Send + Sync>,
    failed: Arc<dyn Fn(AudioError) + Send + Sync>,
}

impl MicSink {
    pub fn new(
        samples: impl Fn(Vec<f32>) + Send + Sync + 'static,
        failed: impl Fn(AudioError) + Send + Sync + 'static,
    ) -> Self {
        Self {
            cutoff: Cutoff::default(),
            samples: Arc::new(samples),
            failed: Arc::new(failed),
        }
    }

    /// What takes the microphone of this sink back.
    pub fn cutoff(&self) -> &Cutoff {
        &self.cutoff
    }

    /// Mono samples at 16 kHz, in order. A microphone that was cut delivers nothing.
    pub fn samples(&self, samples: Vec<f32>) {
        if !self.cutoff.is_cut() {
            (self.samples)(samples);
        }
    }

    /// The device went away (unplugged, reset by the system): the loop ends with the reason.
    pub fn failed(&self, error: AudioError) {
        (self.failed)(error);
    }
}

/// The microphone: mono samples at 16 kHz.
pub trait Microphone: Send {
    /// Starts delivering to `sink` until `stop`. Starting a microphone that runs is an error of
    /// the implementation's choosing; the loop starts one at a time.
    fn start(&mut self, sink: MicSink) -> Result<(), AudioError>;
    fn stop(&mut self);
}

/// The audio of one sentence: mono samples, and the voice's own word timings when it has them.
#[derive(Debug, Clone, PartialEq)]
pub struct SynthesizedSpeech {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
    pub timings: Vec<WordTiming>,
}

impl SynthesizedSpeech {
    pub fn seconds(&self) -> f64 {
        if self.sample_rate == 0 {
            0.0
        } else {
            self.samples.len() as f64 / f64::from(self.sample_rate)
        }
    }
}

/// Said once when a sentence has been heard to its end, or when the speaker failed.
pub struct PlaybackDone(Box<dyn FnOnce(Result<(), AudioError>) + Send>);

impl PlaybackDone {
    pub fn new(done: impl FnOnce(Result<(), AudioError>) + Send + 'static) -> Self {
        Self(Box::new(done))
    }

    pub fn finish(self, result: Result<(), AudioError>) {
        (self.0)(result);
    }
}

/// The loudspeaker.
pub trait Speaker: Send {
    /// Plays `speech` and says `done` when it has been heard to its end. A `stop` before that
    /// drops `done`: a sentence that was cut short is not finished.
    fn play(
        &mut self,
        speech: Arc<SynthesizedSpeech>,
        done: PlaybackDone,
    ) -> Result<(), AudioError>;
    fn stop(&mut self);
    /// Seconds of the speech being played that have been heard, from the audio clock.
    fn position(&self) -> f64;
}

/// A refusal or a failure of a recognizer or of a voice, in words for the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpeechError(pub String);

impl fmt::Display for SpeechError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for SpeechError {}

/// Whether the app may listen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Authorization {
    Authorized,
    Denied(String),
    Unavailable(String),
    /// Not available, for a reason the person can fix: the help says what to do and where.
    Fixable(Help),
}

/// Why the ports of the loop could not be built, in words for the person, and what they can do about
/// it when there is something. A plain `String` is the words alone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupFailure {
    pub text: String,
    pub help: Option<Help>,
}

impl From<String> for SetupFailure {
    fn from(text: String) -> Self {
        Self { text, help: None }
    }
}

impl From<Help> for SetupFailure {
    fn from(help: Help) -> Self {
        Self {
            text: help.to_string(),
            help: Some(help),
        }
    }
}

/// What the person speaks and the words to expect.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpeechSession {
    /// The language as the recognizer takes it, or none for the recognizer's own.
    pub language: Option<String>,
    pub vocabulary: Vec<String>,
}

/// What a recognizer says about the audio it was given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpeechEvent {
    /// The words so far.
    Partial(String),
    /// The words, whole: the recognizer is done.
    Final(String),
    /// The recognizer failed; the loop takes what it had heard as the final text.
    Failed(String),
}

/// Where a recognizer puts its events, from any thread.
#[derive(Clone)]
pub struct RecognitionSink(Arc<dyn Fn(SpeechEvent) + Send + Sync>);

impl RecognitionSink {
    pub fn new(sink: impl Fn(SpeechEvent) + Send + Sync + 'static) -> Self {
        Self(Arc::new(sink))
    }

    pub fn send(&self, event: SpeechEvent) {
        (self.0)(event);
    }
}

/// The recognizers of a catalogue, as the loop starts them. Slice 8b of ADR 0166 implements it.
pub trait SpeechRecognizing: Send {
    /// Whether the app may listen, asking the person when the system asks. It may block.
    fn authorize(&mut self) -> Authorization;
    /// Starts a recognizer for one turn, or one probe. Its events go to `events`.
    fn start(
        &mut self,
        session: &SpeechSession,
        events: RecognitionSink,
    ) -> Result<Box<dyn SpeechRecognizer>, SpeechError>;
}

/// One recognition: the loop feeds it the microphone's audio from the start of the speech.
pub trait SpeechRecognizer: Send {
    /// More audio: mono samples at 16 kHz, in order.
    fn feed(&mut self, samples: &[f32]);
    /// No more audio: say the final text.
    fn finish(&mut self);
    /// Drop what was heard; say nothing more.
    fn cancel(&mut self);
    /// How long, in milliseconds, this recognizer needs after `finish` to say its final text, when
    /// that is more than the loop's `finalize_timeout_ms`: one that reads the whole turn at its end
    /// takes longer for a longer turn. The loop waits that long, and shows a failure when the
    /// text does not come.
    fn final_wait_ms(&self) -> Option<i64> {
        None
    }
}

/// Told to a voice that its sentence is no longer wanted.
#[derive(Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    pub(crate) fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// The voice of a catalogue. Slice 8b of ADR 0166 implements it.
pub trait SpeechSynthesizing: Send + Sync {
    /// The audio of `sentence`. It runs on a thread of the loop's and may take as long as the voice
    /// needs; a voice that can stop early does when `cancel` says so.
    fn synthesize(
        &self,
        sentence: &str,
        cancel: &CancelToken,
    ) -> Result<SynthesizedSpeech, SpeechError>;
}

/// What the person said, and the part of the avatar's last reply they heard if they talked over it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceTurn {
    pub text: String,
    /// The words of the reply that were played before the person interrupted, or none when they did
    /// not interrupt a reply. The pane decides how the agent is told.
    pub heard_of_interrupted_reply: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn a_microphone_that_was_cut_delivers_nothing_and_is_closed_once_however_late_it_registers() {
        let (heard, closed) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let count = Arc::clone(&heard);
        let sink = MicSink::new(
            move |_| {
                count.fetch_add(1, Ordering::Relaxed);
            },
            |_| {},
        );
        sink.samples(vec![0.0]);
        let count = Arc::clone(&closed);
        sink.cutoff().on_cut(move || {
            count.fetch_add(1, Ordering::Relaxed);
        });
        assert_eq!(closed.load(Ordering::Relaxed), 0);
        sink.cutoff().cut();
        sink.cutoff().cut();
        sink.samples(vec![0.0]);
        assert_eq!(heard.load(Ordering::Relaxed), 1);
        assert_eq!(closed.load(Ordering::Relaxed), 1);
        // A microphone that opened after the cut is closed as it registers.
        let count = Arc::clone(&closed);
        sink.cutoff().on_cut(move || {
            count.fetch_add(1, Ordering::Relaxed);
        });
        assert_eq!(closed.load(Ordering::Relaxed), 2);
    }
}
