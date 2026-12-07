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

mod core;
#[cfg(test)]
mod fakes;
mod ports;
#[cfg(test)]
mod tests;

use self::core::{Clock, Event, LoopCore, Spawn};
pub use self::ports::{
    AudioError, Authorization, CancelToken, MicSink, Microphone, PlaybackDone, RecognitionSink,
    Speaker, SpeechError, SpeechEvent, SpeechRecognizer, SpeechRecognizing, SpeechSession,
    SpeechSynthesizing, SynthesizedSpeech, VoiceTurn,
};
use crate::chunker::SentenceChunker;
use crate::config::VoiceTurnConfig;
use crate::front_end::{EndOfTurn, VoiceActivity};
use crate::machine::{VoiceTurnPhase, VoiceTurnState};
use soyeht_protocol::client_policy::{VOICE_FIRST_BUFFER_MS, VOICE_WATCHDOG_MS};
use std::fmt;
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
        }
    }
}

/// Why the loop did not start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VoiceLoopError {
    /// The recognizer is not available, or the person refused: the reason, in words for them.
    NotAuthorized(String),
    Audio(AudioError),
}

impl fmt::Display for VoiceLoopError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAuthorized(reason) => formatter.write_str(reason),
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

/// Where events for the loop's thread go, from any thread.
#[derive(Clone)]
pub(crate) struct Mailbox(Sender<Event>);

impl Mailbox {
    pub(crate) fn post(&self, event: Event) {
        // A loop that has ended takes no more events: what comes late is dropped.
        drop(self.0.send(event));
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
    /// Starts the loop's thread with the ports it runs on. Nothing listens until `start`.
    pub fn spawn(
        ports: VoicePorts,
        options: VoiceLoopOptions,
        hooks: VoiceHooks,
    ) -> std::io::Result<Self> {
        let (sender, receiver) = mpsc::channel();
        let mailbox = Mailbox(sender);
        let status = Arc::new(Mutex::new(LoopStatus::default()));
        let clock: Arc<dyn Clock> = Arc::new(SystemClock(Instant::now()));
        let core = LoopCore::new(
            ports,
            options,
            hooks,
            clock,
            Arc::new(Threads),
            mailbox.clone(),
            status.clone(),
        );
        // The thread ends by itself, on `Shutdown` or when every sender is gone.
        drop(
            std::thread::Builder::new()
                .name("soyeht-voice-loop".to_owned())
                .spawn(move || run(core, &receiver))?,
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
            reply: None,
        });
    }

    /// Starts the loop with no microphone and no recognizer: the avatar speaks what the agent says,
    /// and a key or a click stops it. It needs no permission and opens no device but the loudspeaker.
    pub fn start_speaking(&self) {
        self.mailbox.post(Event::Start {
            listening: false,
            reply: None,
        });
    }

    /// Stops listening and speaking. The agent's work goes on: its messages are spoken if the loop
    /// is started again.
    pub fn stop(&self) {
        self.mailbox.post(Event::Stop);
    }

    /// The person pressed the key or clicked to stop the avatar, or to drop what they were saying.
    pub fn interrupt(&self) {
        self.mailbox.post(Event::Interrupt);
    }

    /// The message `id` of the avatar has grown to `markdown`, whole when `is_final`.
    pub fn reply_updated(&self, markdown: &str, is_final: bool, id: &str) {
        self.mailbox.post(Event::ReplyUpdated {
            markdown: markdown.to_owned(),
            is_final,
            id: id.to_owned(),
        });
    }

    /// The reply to the person's turn ended with nothing to say (it failed, or was only code).
    pub fn reply_ended(&self) {
        self.mailbox.post(Event::ReplyEnded);
    }

    /// The agent did not take the person's turn (`VoiceHooks::on_turn` sent it and it was refused):
    /// the loop stops waiting for a reply, and says why in `LoopStatus::failure`.
    pub fn turn_refused(&self, reason: &str) {
        self.mailbox.post(Event::TurnRefused(reason.to_owned()));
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
        self.mailbox.post(Event::Shutdown);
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
