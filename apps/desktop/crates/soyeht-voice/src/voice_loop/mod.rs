//! The voice loop of an avatar pane on the Windows and Linux app (ADR 0166, slice 8a; contract 20
//! section 7): the microphone, the voice-activity and end-of-turn models and the turn machine decide
//! when the person has spoken; a recognizer turns the audio into text that goes out as a
//! [`VoiceTurn`]; the agent's replies come back as text, are cut into sentences, spoken one by one,
//! and can be talked over (the Windows and Linux launch mode is half duplex: the microphone is not
//! heard while the avatar speaks, and a key or a click interrupts it).
//!
//! The loop holds no conversation rules of its own: when to listen, speak or give way is
//! [`crate::VoiceTurnMachine`], and what the agent says and how is the agent's. The pane drives it
//! (`start`, `reply_updated` for each growth of a message of the avatar with the message's
//! identity, `reply_ended`, `interrupt`, `stop`) and gets the person's turn and the cancelled
//! reply through [`VoiceHooks`]. The loop runs on a thread of its own; the hooks run on it, and
//! must not wait for the loop.

#[cfg(test)]
mod behind_tests;
mod core;
#[cfg(test)]
mod fakes;
#[cfg(test)]
mod fix_tests;
mod ports;
mod session;
#[cfg(test)]
pub(crate) mod tests;

use self::core::{Clock, Event, LoopCore, Spawn};
pub use self::ports::{
    AudioError, Authorization, CancelToken, Cutoff, MicSink, Microphone, PlaybackDone,
    RecognitionSink, SetupFailure, Speaker, SpeechError, SpeechEvent, SpeechRecognizer,
    SpeechRecognizing, SpeechSession, SpeechSynthesizing, SynthesizedSpeech, VoiceTurn,
};
pub use self::session::{LoopSession, RefusedSession};
use crate::chunker::SentenceChunker;
use crate::config::VoiceTurnConfig;
use crate::front_end::{EndOfTurn, VoiceActivity};
use crate::guidance::Help;
use crate::machine::{VoiceTurnPhase, VoiceTurnState};
use soyeht_protocol::client_policy::{VOICE_FIRST_BUFFER_MS, VOICE_WATCHDOG_MS};
use std::fmt;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// What the stage and the pane read of the loop.
#[derive(Debug, Clone)]
pub struct LoopStatus {
    pub state: VoiceTurnState,
    pub phase: VoiceTurnPhase,
    /// What the recognizer has heard of the person's turn so far.
    pub partial_transcript: String,
    /// The microphone's loudness, 0 to 1, per frame.
    pub input_level: f32,
    /// The loudness of what is playing, 0 to 1, about every 16 ms while the avatar speaks.
    pub output_level: f32,
    /// The sentence being heard, with the audio and the timings the voice reported.
    pub current_sentence: Option<String>,
    pub current_speech: Option<Arc<SynthesizedSpeech>>,
    /// Seconds of `current_speech` that have been heard.
    pub playback_position: f64,
    /// Why the last thing failed (a recognizer, a voice, a model, the audio), until the next turn
    /// starts. A failure of the audio ends the loop.
    pub failure: Option<String>,
    /// What the person can do about `failure`, when there is something (`Help`).
    pub help: Option<Help>,
}

/// A level that moved by less than this is not a change the stage can show.
const LEVEL_STEP: f32 = 0.01;

impl LoopStatus {
    /// A failure with nothing the person can do about it but read it.
    pub(crate) fn fail(&mut self, reason: String) {
        self.fail_with(reason, None);
    }

    pub(crate) fn fail_with(&mut self, reason: String, help: Option<Help>) {
        self.failure = Some(reason);
        self.help = help;
    }

    pub(crate) fn clear_failure(&mut self) {
        self.failure = None;
        self.help = None;
    }

    /// Whether the stage would draw something else for `shown`: the loudness counts when it moved by
    /// a step the stage can see, and the sentence that plays by its identity.
    pub(crate) fn differs_on_stage(&self, shown: &Self) -> bool {
        let same_speech = match (&self.current_speech, &shown.current_speech) {
            (Some(now), Some(then)) => Arc::ptr_eq(now, then),
            (None, None) => true,
            _ => false,
        };
        self.state != shown.state
            || self.phase != shown.phase
            || self.partial_transcript != shown.partial_transcript
            || self.current_sentence != shown.current_sentence
            || !same_speech
            || self.playback_position != shown.playback_position
            || self.failure != shown.failure
            || self.help != shown.help
            || (self.input_level - shown.input_level).abs() >= LEVEL_STEP
            || (self.output_level - shown.output_level).abs() >= LEVEL_STEP
    }
}

impl Default for LoopStatus {
    fn default() -> Self {
        Self {
            state: VoiceTurnState::Idle,
            phase: VoiceTurnPhase::Off,
            partial_transcript: String::new(),
            input_level: 0.0,
            output_level: 0.0,
            current_sentence: None,
            current_speech: None,
            playback_position: 0.0,
            failure: None,
            help: None,
        }
    }
}

/// Why the loop did not start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VoiceLoopError {
    /// The recognizer is not available, or the person refused: the reason, in words for them.
    NotAuthorized(String),
    /// Not available, for a reason the person can fix.
    Help(Help),
    Audio(AudioError),
}

impl VoiceLoopError {
    /// What the person can do about it, when there is something.
    pub fn help(&self) -> Option<Help> {
        match self {
            Self::Help(help) => Some(*help),
            Self::Audio(error) => error.help(),
            Self::NotAuthorized(_) => None,
        }
    }
}

impl fmt::Display for VoiceLoopError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAuthorized(reason) => formatter.write_str(reason),
            Self::Help(help) => help.fmt(formatter),
            Self::Audio(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for VoiceLoopError {}

/// What the loop runs on.
pub struct VoicePorts {
    pub microphone: Box<dyn Microphone>,
    pub speaker: Box<dyn Speaker>,
    pub recognizing: Box<dyn SpeechRecognizing>,
    pub synthesizer: Arc<dyn SpeechSynthesizing>,
    /// The voice-activity model, or the loudness detector when there is none.
    pub activity: Box<dyn VoiceActivity>,
    /// The end-of-turn model, or `SilenceEndOfTurn` when there is none.
    pub end_of_turn: Arc<dyn EndOfTurn>,
}

/// What the loop tells the pane.
pub struct VoiceHooks {
    /// The person finished a turn: send it to the avatar's agent.
    pub on_turn: Box<dyn FnMut(VoiceTurn) + Send>,
    /// The agent's reply is no longer wanted (the person spoke, or stopped it): cancel it.
    pub on_cancel_reply: Box<dyn FnMut() + Send>,
    /// What the stage reads (`LoopStatus`) changed: the pane asks for a redraw. It is called from the
    /// loop's thread, at most once for each event the loop handles, so it must be quick and must not
    /// wait for the loop.
    pub on_change: Box<dyn FnMut() + Send>,
}

pub struct VoiceLoopOptions {
    pub turn: VoiceTurnConfig,
    pub session: SpeechSession,
    pub sentences: SentenceChunker,
    /// The loop ends with a message when the microphone delivers no audio for this long...
    pub watchdog_ms: i64,
    /// ...or when it delivers none at all within this long of the start.
    pub first_buffer_ms: i64,
}

impl VoiceLoopOptions {
    /// The Windows and Linux app's options: half duplex, because nothing there cancels the echo of
    /// the loudspeaker (ADR 0166).
    pub fn half_duplex() -> Self {
        Self {
            turn: VoiceTurnConfig {
                half_duplex: true,
                ..VoiceTurnConfig::default()
            },
            session: SpeechSession::default(),
            sentences: SentenceChunker::default(),
            watchdog_ms: i64::try_from(VOICE_WATCHDOG_MS).unwrap_or(i64::MAX),
            first_buffer_ms: i64::try_from(VOICE_FIRST_BUFFER_MS).unwrap_or(i64::MAX),
        }
    }
}

/// How many buffers of the microphone may wait for the loop's thread: about ten seconds of 10 ms
/// callbacks. A loop that is further behind than that (a voice or a device that blocks it) drops the
/// audio that comes, rather than holding more and more of it. Nothing else is ever dropped: a stop,
/// the end of a sentence, a recognizer's final text and the rest of what the loop is told are few and
/// small, and a loop that missed one would be deaf or stuck for good.
const MAILBOX_AUDIO_BUFFERS: usize = 1_024;

/// Where events for the loop's thread go, from any thread. A post never waits, so it is safe on the
/// audio threads.
#[derive(Clone)]
pub(crate) struct Mailbox {
    events: Sender<Event>,
    /// The buffers of the microphone that are in the mailbox now.
    audio_waiting: Arc<AtomicUsize>,
    /// How many times the loop was stopped from outside, counted when it is asked, not when the loop's
    /// thread gets to it.
    stops: Arc<AtomicU64>,
    /// The microphone that is open or opening, for a stop to take back.
    microphone: Arc<Mutex<Option<Cutoff>>>,
    /// The growth of the avatar's messages that the loop has not read yet, the latest of each.
    replies: Arc<Mutex<PendingReplies>>,
}

/// A message of the avatar as it stands, for the loop to read.
pub(crate) struct PendingReply {
    pub(crate) id: String,
    pub(crate) markdown: String,
    pub(crate) is_final: bool,
}

/// Every update of a growing message says the whole message so far, so a loop that is behind needs
/// only the last: while its thread is blocked (a device that opens, a permission that is asked) the
/// pane's updates do not pile up one per frame.
#[derive(Default)]
pub(crate) struct PendingReplies {
    items: Vec<PendingReply>,
    /// An `Event::Replies` is in the mailbox already.
    announced: bool,
}

impl Mailbox {
    pub(crate) fn new() -> (Self, Receiver<Event>) {
        let (events, receiver) = mpsc::channel();
        let mailbox = Self {
            events,
            audio_waiting: Arc::default(),
            stops: Arc::default(),
            microphone: Arc::default(),
            replies: Arc::default(),
        };
        (mailbox, receiver)
    }

    pub(crate) fn post(&self, event: Event) {
        if matches!(event, Event::Samples { .. })
            && self.audio_waiting.fetch_add(1, Ordering::Relaxed) >= MAILBOX_AUDIO_BUFFERS
        {
            self.audio_taken();
            return;
        }
        // A loop that has ended takes no more events: what comes late is dropped.
        drop(self.events.send(event));
    }

    /// The loop took a buffer of the microphone out of the mailbox.
    pub(crate) fn audio_taken(&self) {
        // A count that is already zero (a test that handles an event it never posted) stays there.
        let mut count = self.audio_waiting.load(Ordering::Relaxed);
        while count > 0 {
            match self.audio_waiting.compare_exchange_weak(
                count,
                count - 1,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => break,
                Err(now) => count = now,
            }
        }
    }

    /// The loop is being stopped from outside. The microphone is closed here and now.
    pub(crate) fn note_stop(&self) {
        let mut microphone = self
            .microphone
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        self.stops.fetch_add(1, Ordering::Relaxed);
        if let Some(cutoff) = microphone.take() {
            cutoff.cut();
        }
        drop(microphone);
        // What the avatar said before the stop is not spoken after it.
        let mut pending = self.replies.lock().unwrap_or_else(PoisonError::into_inner);
        pending.items.clear();
        pending.announced = false;
    }

    /// The microphone that is about to open for a start asked after `stops` stops: the next stop
    /// takes it back, and one that came since already has.
    pub(crate) fn arm(&self, cutoff: Cutoff, stops: u64) {
        let mut microphone = self
            .microphone
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if self.stops() == stops {
            *microphone = Some(cutoff);
        } else {
            cutoff.cut();
        }
    }

    pub(crate) fn stops(&self) -> u64 {
        self.stops.load(Ordering::Relaxed)
    }

    /// The message `id` has grown to `markdown`: the loop reads the latest of each message, in the
    /// order they began.
    pub(crate) fn reply(&self, markdown: &str, is_final: bool, id: &str) {
        let announce = {
            let mut pending = self.replies.lock().unwrap_or_else(PoisonError::into_inner);
            match pending.items.iter_mut().find(|reply| reply.id == id) {
                Some(reply) => {
                    markdown.clone_into(&mut reply.markdown);
                    reply.is_final = is_final;
                }
                None => pending.items.push(PendingReply {
                    id: id.to_owned(),
                    markdown: markdown.to_owned(),
                    is_final,
                }),
            }
            !std::mem::replace(&mut pending.announced, true)
        };
        if announce {
            self.post(Event::Replies);
        }
    }

    /// What the messages have grown to since the loop last looked, unless a stop is still owed.
    pub(crate) fn take_replies(&self, stops_seen: u64) -> Vec<PendingReply> {
        let mut pending = self.replies.lock().unwrap_or_else(PoisonError::into_inner);
        if stops_seen < self.stops() {
            return Vec::new();
        }
        pending.announced = false;
        std::mem::take(&mut pending.items)
    }
}

struct SystemClock(Instant);

impl Clock for SystemClock {
    fn now_ms(&self) -> i64 {
        i64::try_from(self.0.elapsed().as_millis()).unwrap_or(i64::MAX)
    }
}

/// Work that takes time (a voice, an end-of-turn model) runs on a thread of its own.
struct Threads;

impl Spawn for Threads {
    fn spawn(&self, work: Box<dyn FnOnce() + Send>) -> bool {
        std::thread::Builder::new()
            .name("soyeht-voice-work".to_owned())
            .spawn(work)
            .is_ok()
    }
}

/// The loop, on its thread. Dropping it stops the microphone.
pub struct VoiceLoop {
    mailbox: Mailbox,
    status: Arc<Mutex<LoopStatus>>,
}

impl VoiceLoop {
    /// Starts the loop's thread, which builds the ports it runs on: opening the speech runtime and its
    /// models takes as long as it takes, on that thread and not on the caller's. Ports that cannot be
    /// built (a recognizer that is not installed) are the reason in `LoopStatus::failure`, with the
    /// phase left `Off`, and the loop's thread ends. Nothing listens until `start`.
    pub fn spawn(
        ports: impl FnOnce() -> Result<VoicePorts, SetupFailure> + Send + 'static,
        options: VoiceLoopOptions,
        mut hooks: VoiceHooks,
    ) -> std::io::Result<Self> {
        let (mailbox, receiver) = Mailbox::new();
        let status = Arc::new(Mutex::new(LoopStatus::default()));
        let (own_mailbox, own_status) = (mailbox.clone(), status.clone());
        // The loop's thread tells the pane that it died (a panic of a model or a device): its
        // `on_change` is shared with the guard that does.
        let on_change = Arc::new(Mutex::new(std::mem::replace(
            &mut hooks.on_change,
            Box::new(|| {}),
        )));
        let for_core = Arc::clone(&on_change);
        hooks.on_change = Box::new(move || notify_pane(&for_core));
        let guard_status = status.clone();
        // The thread ends by itself, on `Shutdown`.
        drop(
            std::thread::Builder::new()
                .name("soyeht-voice-loop".to_owned())
                .spawn(move || {
                    let _died = DiedGuard {
                        status: guard_status,
                        on_change,
                    };
                    let ports = match ports() {
                        Ok(ports) => ports,
                        Err(reason) => {
                            {
                                let mut status =
                                    own_status.lock().unwrap_or_else(PoisonError::into_inner);
                                status.fail_with(reason.text, reason.help);
                            }
                            (hooks.on_change)();
                            return;
                        }
                    };
                    let clock: Arc<dyn Clock> = Arc::new(SystemClock(Instant::now()));
                    let core = LoopCore::new(
                        ports,
                        options,
                        hooks,
                        clock,
                        Arc::new(Threads),
                        own_mailbox,
                        own_status,
                    );
                    run(core, &receiver);
                })?,
        );
        Ok(Self { mailbox, status })
    }

    /// Starts listening, and returns at once: the recognizer's permission and the microphone's opening
    /// are waited for on the loop's thread. A refusal or a device that cannot open leaves the loop off
    /// with the reason in `LoopStatus::failure` (and `on_change` called). A `start` of a loop that
    /// runs does nothing.
    pub fn start(&self) {
        self.mailbox.post(Event::Start {
            listening: true,
            stops: self.mailbox.stops(),
        });
    }

    /// Starts the loop with no microphone and no recognizer: the avatar speaks what the agent says,
    /// and a key or a click stops it. It needs no permission and opens no device but the loudspeaker.
    pub fn start_speaking(&self) {
        self.mailbox.post(Event::Start {
            listening: false,
            stops: self.mailbox.stops(),
        });
    }

    /// Stops listening and speaking. The agent's work goes on: its messages are spoken if the loop
    /// is started again.
    pub fn stop(&self) {
        self.mailbox.note_stop();
        self.mailbox.post(Event::Stop);
    }

    /// The person pressed the key or clicked to stop the avatar, or to drop what they were saying.
    pub fn interrupt(&self) {
        self.mailbox.post(Event::Interrupt);
    }

    /// The message `id` of the avatar has grown to `markdown`, whole when `is_final`.
    pub fn reply_updated(&self, markdown: &str, is_final: bool, id: &str) {
        self.mailbox.reply(markdown, is_final, id);
    }

    /// The reply to the person's turn ended with nothing to say (it failed, or was only code).
    pub fn reply_ended(&self) {
        self.mailbox.post(Event::ReplyEnded);
    }

    /// Whether the agent is waiting for the person's answer (a permission or a question).
    pub fn set_awaiting_answer(&self, awaiting: bool) {
        self.mailbox.post(Event::AwaitingAnswer(awaiting));
    }

    pub fn status(&self) -> LoopStatus {
        self.status
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl Drop for VoiceLoop {
    /// Does not wait: the loop's thread stops the microphone and the loudspeaker and ends by itself,
    /// so dropping the loop on the window's thread never waits for a device or a permission.
    fn drop(&mut self) {
        self.mailbox.note_stop();
        self.mailbox.post(Event::Shutdown);
    }
}

fn notify_pane(on_change: &Mutex<Box<dyn FnMut() + Send>>) {
    (on_change.lock().unwrap_or_else(PoisonError::into_inner))();
}

/// What the pane says when the loop's own thread died (`core` has the texts for a worker that failed).
pub(crate) const LOOP_DIED: &str = "The voice stopped unexpectedly.";

/// Held by the loop's thread: when it ends by a panic (a model, a device), the pane would wait for
/// ever for a loop that is gone, so the loop is off, with a failure, and the pane is told.
struct DiedGuard {
    status: Arc<Mutex<LoopStatus>>,
    on_change: Arc<Mutex<Box<dyn FnMut() + Send>>>,
}

impl Drop for DiedGuard {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            return;
        }
        {
            let mut status = self.status.lock().unwrap_or_else(PoisonError::into_inner);
            status.phase = VoiceTurnPhase::Off;
            status.state = VoiceTurnState::Idle;
            status.current_sentence = None;
            status.current_speech = None;
            status.playback_position = 0.0;
            status.input_level = 0.0;
            status.output_level = 0.0;
            status.fail(LOOP_DIED.to_owned());
        }
        // A hook that panics while this thread already is would abort the process: it is not let, and
        // there is nothing more to do for a pane whose own hook failed.
        drop(std::panic::catch_unwind(std::panic::AssertUnwindSafe(
            || {
                notify_pane(&self.on_change);
            },
        )));
    }
}

/// The loop's thread: events as they come, and a wake-up of the clock when none does.
fn run(mut core: LoopCore, events: &Receiver<Event>) {
    loop {
        let wait = Duration::from_millis(u64::try_from(core.next_wake_ms()).unwrap_or(16));
        match events.recv_timeout(wait) {
            Ok(Event::Shutdown) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                core.stop();
                return;
            }
            Ok(event) => core.handle(event),
            Err(mpsc::RecvTimeoutError::Timeout) => core.handle(Event::Tick),
        }
        core.tick_if_due();
    }
}
