//! The voice loop's brain: one owner of the turn machine, the front end, the recognizer, the
//! reply feed and the queue of sentences, driven by events. It runs on one thread (see
//! `VoiceLoop`) and nothing in it waits: the work that takes time (a voice, an end-of-turn model)
//! runs on threads of its own and comes back as an event. Tests drive it with a manual clock and
//! workers that run on the spot.

mod speaking;

use super::*;
use crate::front_end::{EndOfTurn, FrontEnd, ModelError, SAMPLE_RATE, speech_level};
use crate::heard::heard_text;
use crate::machine::{VoiceTurnAction, VoiceTurnInput, VoiceTurnMachine, VoiceTurnPhase, joined};
use crate::reply_feed::ReplyFeed;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

/// What the person is told when a worker fails, one text for each way it can: the voice that panics on a
/// sentence, the voice's thread that cannot start, the end-of-turn model that panics and its thread
/// that cannot start. (The loop's own thread dying is `LOOP_DIED`.)
pub(super) const VOICE_PANICKED: &str = "The voice stopped while making a sentence.";
pub(super) const VOICE_THREAD_FAILED: &str = "The voice could not start.";
pub(super) const END_OF_TURN_PANICKED: &str = "The end-of-turn check stopped unexpectedly.";
pub(super) const END_OF_TURN_THREAD_FAILED: &str = "The end-of-turn check could not start.";

/// Runs work of a worker thread (a voice, the end-of-turn model). A panic is caught, logged by its kind
/// (never its message, which can carry a path or a sentence) and given back as `None`, so the loop is
/// always answered: a worker that died without a word would leave the loop waiting for ever.
pub(super) fn guarded<T>(what: &str, work: impl FnOnce() -> T) -> Option<T> {
    match soyeht_platform::crash::caught(work) {
        Ok(answer) => Some(answer),
        Err(panic) => {
            drop(panic);
            soyeht_platform::log::event("voice.work_panicked", &[("work", what)]);
            None
        }
    }
}

/// What reaches the loop's thread.
pub(crate) enum Event {
    /// Start listening, or only speaking (no microphone, no recognizer). `stops` is how many times
    /// the loop had been stopped when the start was asked for: a stop that came after it, while the
    /// loop waited for the person's permission, cancels it.
    Start {
        listening: bool,
        stops: u64,
    },
    Stop,
    Interrupt,
    /// The avatar's messages grew: read what the mailbox holds of them.
    Replies,
    ReplyEnded,
    AwaitingAnswer(bool),
    /// From the microphone that was started as `generation`: what a microphone that was stopped
    /// says late is not the one running now.
    Samples {
        generation: u64,
        samples: Vec<f32>,
    },
    AudioFailed {
        generation: u64,
        error: AudioError,
    },
    Recognition {
        id: u64,
        event: SpeechEvent,
    },
    EndOfTurn {
        epoch: u64,
        id: u64,
        result: Result<bool, ModelError>,
    },
    Synthesized {
        job: u64,
        result: Result<Arc<SynthesizedSpeech>, SpeechError>,
    },
    PlaybackEnded {
        epoch: u64,
        result: Result<(), AudioError>,
    },
    Tick,
    Shutdown,
}

/// Wall time and threads, which tests replace.
pub trait Clock: Send + Sync {
    /// Milliseconds on a monotonic clock.
    fn now_ms(&self) -> i64;
}

pub trait Spawn: Send + Sync {
    /// Runs `work` on a thread of its own; false when no thread could be started.
    fn spawn(&self, work: Box<dyn FnOnce() + Send>) -> bool;
}

/// The phases in which a sentence of the reply may start to play.
const MAY_PLAY: [VoiceTurnPhase; 4] = [
    VoiceTurnPhase::Waiting,
    VoiceTurnPhase::WaitingReply,
    VoiceTurnPhase::Playing,
    VoiceTurnPhase::Probing,
];
/// The phases in which a reply that has nothing more to say ends.
const REPLY_OVER_IN: [VoiceTurnPhase; 4] = [
    VoiceTurnPhase::WaitingReply,
    VoiceTurnPhase::Playing,
    VoiceTurnPhase::Probing,
    VoiceTurnPhase::ProbingWait,
];

/// What the person is told when the recognizer did not give its words in the time it had.
const RECOGNIZER_TOO_SLOW: &str =
    "The recognizer did not answer in time, so what you said was lost.";

/// When the microphone last delivered a buffer, stamped where it arrives (the audio thread): the
/// loop's own work cannot be what makes it late.
pub(crate) struct AudioStamp {
    last: AtomicI64,
}

impl AudioStamp {
    pub(crate) fn new() -> Self {
        Self {
            last: AtomicI64::new(-1),
        }
    }

    fn mark(&self, now: i64) {
        self.last.store(now, Ordering::Relaxed);
    }

    fn reset(&self) {
        self.last.store(-1, Ordering::Relaxed);
    }

    fn last(&self) -> Option<i64> {
        Some(self.last.load(Ordering::Relaxed)).filter(|at| *at >= 0)
    }
}

/// One voice's work on a sentence, started ahead of time and kept until the sentence is taken.
struct Job {
    cancel: CancelToken,
    result: Option<Result<Arc<SynthesizedSpeech>, SpeechError>>,
}

/// What the loop is doing about the queue of sentences.
enum Speaking {
    Idle,
    /// Waiting for the voice to make the audio of a sentence.
    Making {
        sentence: String,
        job: u64,
    },
    /// The sentence is playing, under this epoch of the speaker.
    Playing {
        sentence: String,
        speech: Arc<SynthesizedSpeech>,
        started_ms: i64,
        deadline_ms: i64,
    },
}

/// Two synthesis failures in a row mean the voice is broken; drop the rest of the reply.
const MAX_SYNTHESIS_FAILURES: u8 = 2;

pub(crate) struct LoopCore {
    microphone: Box<dyn Microphone>,
    speaker: Box<dyn Speaker>,
    recognizing: Box<dyn SpeechRecognizing>,
    synthesizer: Arc<dyn SpeechSynthesizing>,
    end_of_turn: Arc<dyn EndOfTurn>,
    hooks: VoiceHooks,
    /// What the pane was last told; it is told again only when what the stage reads is not this.
    shown: LoopStatus,
    /// Which start of the microphone is the one running; what an earlier one says late is no one's.
    mic_generation: Arc<AtomicU64>,
    /// How many of the stops that were asked for from outside the loop has handled.
    stops_seen: u64,
    /// The microphone is open: a loop that only speaks has none to watch.
    listening: bool,
    session: SpeechSession,
    watchdog_ms: i64,
    first_buffer_ms: i64,
    clock: Arc<dyn Clock>,
    spawner: Arc<dyn Spawn>,
    mailbox: Mailbox,
    status: Arc<Mutex<LoopStatus>>,
    stamp: Arc<AudioStamp>,

    machine: VoiceTurnMachine,
    front_end: FrontEnd,
    /// The microphone's clock, in milliseconds: the end of the last frame.
    mic_ms: i64,
    started_ms: i64,
    last_watch_ms: i64,
    last_tick_ms: i64,

    recognizer: Option<Box<dyn SpeechRecognizer>>,
    /// The recognizer is given the microphone's audio until the turn ends.
    feeding: bool,
    /// The recognizer was told the turn is over and has not given its final text.
    finishing: bool,
    /// The microphone's samples that the recognizer has been given.
    fed_until: usize,
    recognition: u64,
    last_partial: String,
    recognizer_failed_in_turn: bool,
    end_of_turn_epoch: u64,

    replies: ReplyFeed,
    sentences: VecDeque<String>,
    /// A sentence whose voice is ready but that was not spoken because the person began to talk: it
    /// is spoken first when the floor is free, with the audio it already has.
    held: Option<(String, Arc<SynthesizedSpeech>)>,
    /// The voice's work on the sentence after the one being spoken (or held), started ahead of time
    /// and kept until that sentence is taken, so it is made once.
    prefetched: Option<(String, u64)>,
    jobs: HashMap<u64, Job>,
    job_count: u64,
    played: Vec<String>,
    /// A turn was sent and its reply has not begun: the loop is still thinking, not done.
    awaiting_reply: bool,
    /// The agent is waiting for the person's answer (a permission or a question).
    awaiting_answer: bool,
    /// The agent waited for an answer while this speech was heard: do not cancel its turn.
    probe_awaiting_answer: bool,
    speaking: Speaking,
    /// Counts each sentence and cut, so an end of a sentence no longer playing changes nothing.
    speech_epoch: u64,
    /// The current failure line is from the loudspeaker; cleared once a later sentence plays.
    speaker_failed: bool,
    synthesis_failures: u8,
    heard_on_interruption: Option<String>,
}

impl LoopCore {
    pub(crate) fn new(
        ports: VoicePorts,
        options: VoiceLoopOptions,
        hooks: VoiceHooks,
        clock: Arc<dyn Clock>,
        spawner: Arc<dyn Spawn>,
        mailbox: Mailbox,
        status: Arc<Mutex<LoopStatus>>,
    ) -> Self {
        Self {
            microphone: ports.microphone,
            speaker: ports.speaker,
            recognizing: ports.recognizing,
            synthesizer: ports.synthesizer,
            end_of_turn: ports.end_of_turn,
            hooks,
            shown: LoopStatus::default(),
            mic_generation: Arc::default(),
            stops_seen: 0,
            listening: false,
            session: options.session,
            watchdog_ms: options.watchdog_ms,
            first_buffer_ms: options.first_buffer_ms,
            clock,
            spawner,
            mailbox,
            status,
            stamp: Arc::new(AudioStamp::new()),
            machine: VoiceTurnMachine::new(options.turn),
            front_end: FrontEnd::new(ports.activity),
            mic_ms: 0,
            started_ms: 0,
            last_watch_ms: 0,
            last_tick_ms: 0,
            recognizer: None,
            feeding: false,
            finishing: false,
            fed_until: 0,
            recognition: 0,
            last_partial: String::new(),
            recognizer_failed_in_turn: false,
            end_of_turn_epoch: 0,
            replies: ReplyFeed::new(options.sentences),
            sentences: VecDeque::new(),
            held: None,
            prefetched: None,
            jobs: HashMap::new(),
            job_count: 0,
            played: Vec::new(),
            awaiting_reply: false,
            awaiting_answer: false,
            probe_awaiting_answer: false,
            speaking: Speaking::Idle,
            speech_epoch: 0,
            speaker_failed: false,
            synthesis_failures: 0,
            heard_on_interruption: None,
        }
    }

    fn generation(&self) -> u64 {
        self.mic_generation.load(Ordering::Relaxed)
    }

    fn publish<R>(&self, change: impl FnOnce(&mut LoopStatus) -> R) -> R {
        let mut status = self.status.lock().unwrap_or_else(PoisonError::into_inner);
        change(&mut status)
    }

    /// Tells the pane, once, that what the stage reads changed while an event was handled. An event
    /// that leaves it as it was (a frame of silence, a phase that stays) asks for no redraw.
    pub(super) fn notify(&mut self) {
        {
            let status = self.status.lock().unwrap_or_else(PoisonError::into_inner);
            if !status.differs_on_stage(&self.shown) {
                return;
            }
            self.shown = status.clone();
        }
        (self.hooks.on_change)();
    }

    pub(crate) fn handle(&mut self, event: Event) {
        self.dispatch(event);
        self.notify();
    }

    fn dispatch(&mut self, event: Event) {
        match event {
            // A start that fails is told in `LoopStatus::failure`; there is no one else to tell.
            Event::Start { listening, stops } => drop(self.begin(listening, stops)),
            Event::Stop => {
                self.stops_seen += 1;
                self.stop();
            }
            Event::Shutdown => self.stop(),
            Event::Interrupt => self.interrupt(),
            Event::Replies => {
                for reply in self.mailbox.take_replies(self.stops_seen) {
                    self.reply_updated(&reply.markdown, reply.is_final, &reply.id);
                }
            }
            Event::ReplyEnded => {
                self.awaiting_reply = false;
                self.replies.finish_pending();
                self.pump();
            }
            Event::AwaitingAnswer(awaiting) => self.set_awaiting_answer(awaiting),
            Event::Samples {
                generation,
                samples,
            } => {
                self.mailbox.audio_taken();
                // Audio that waited behind a stop that is already asked for is not heard.
                if generation == self.generation() && self.stops_seen >= self.mailbox.stops() {
                    self.feed(&samples);
                }
            }
            Event::AudioFailed { generation, error } => {
                if generation == self.generation() {
                    self.audio_error(error);
                }
            }
            Event::Recognition { id, event } => self.recognized(id, event),
            Event::EndOfTurn { epoch, id, result } => self.end_of_turn_answer(epoch, id, result),
            Event::Synthesized { job, result } => self.synthesized(job, result),
            Event::PlaybackEnded { epoch, result } => self.playback_ended(epoch, result),
            Event::Tick => self.tick(),
        }
    }

    // Lifecycle

    /// Starts, and says why it could not in `LoopStatus::failure`.
    pub(super) fn begin(&mut self, listening: bool, stops: u64) -> Result<(), VoiceLoopError> {
        let result = self.start(listening, stops);
        if let Err(error) = &result {
            self.fail_with(error.to_string(), error.help());
        }
        result
    }

    /// Asks for the recognizer's permission, then listens; or, with no `listening`, only speaks what
    /// the agent says: no permission, no microphone, no recognizer.
    fn start(&mut self, listening: bool, stops: u64) -> Result<(), VoiceLoopError> {
        if self.machine.phase() != VoiceTurnPhase::Off {
            return Ok(());
        }
        if !listening {
            self.listening = false;
            self.mic_ms = 0;
            self.last_watch_ms = self.clock.now_ms();
            self.speaker_failed = false;
            self.publish(|status| status.clear_failure());
            self.send(VoiceTurnInput::Start);
            return Ok(());
        }
        match self.recognizing.authorize() {
            Authorization::Authorized => {}
            Authorization::Denied(reason) | Authorization::Unavailable(reason) => {
                return Err(VoiceLoopError::NotAuthorized(reason));
            }
            Authorization::Fixable(help) => return Err(VoiceLoopError::Help(help)),
        }
        // The permission may have taken as long as the person's answer: a stop that came meanwhile
        // is not undone by opening the microphone.
        if self.mailbox.stops() != stops {
            return Ok(());
        }
        self.front_end.reset();
        self.stamp.reset();
        let generation = self.mic_generation.fetch_add(1, Ordering::Relaxed) + 1;
        let current = self.mic_generation.clone();
        let (samples, failed) = (self.mailbox.clone(), self.mailbox.clone());
        let (clock, stamp) = (self.clock.clone(), self.stamp.clone());
        // A device that fails says it once: a stream that ends can call its error callback again and
        // again while the loop's thread is not looking.
        let reported = AtomicBool::new(false);
        let sink = MicSink::new(
            move |chunk| {
                // A microphone that was stopped does not keep the watch from noticing the new one.
                if current.load(Ordering::Relaxed) != generation {
                    return;
                }
                stamp.mark(clock.now_ms());
                samples.post(Event::Samples {
                    generation,
                    samples: chunk,
                });
            },
            move |error| {
                if !reported.swap(true, Ordering::Relaxed) {
                    failed.post(Event::AudioFailed { generation, error });
                }
            },
        );
        // A Stop takes the microphone back itself, from the thread that asks: this one may be
        // waiting on the loudspeaker.
        self.mailbox.arm(sink.cutoff().clone(), stops);
        self.microphone.start(sink).map_err(VoiceLoopError::Audio)?;
        self.listening = true;
        self.mic_ms = 0;
        self.started_ms = self.clock.now_ms();
        self.last_watch_ms = self.started_ms;
        self.speaker_failed = false;
        self.recognizer = None;
        self.feeding = false;
        self.fed_until = 0;
        self.publish(|status| status.clear_failure());
        self.send(VoiceTurnInput::Start);
        Ok(())
    }

    pub(crate) fn stop(&mut self) {
        self.listening = false;
        self.mic_generation.fetch_add(1, Ordering::Relaxed);
        self.send(VoiceTurnInput::Stop);
        self.end_of_turn_epoch += 1;
        self.cancel_recognition();
        self.recognizer_failed_in_turn = false;
        self.cut_speaking();
        self.sentences.clear();
        self.held = None;
        self.played.clear();
        self.awaiting_reply = false;
        self.probe_awaiting_answer = false;
        self.speaker_failed = false;
        self.speaker.stop();
        self.microphone.stop();
        self.publish(|status| {
            status.input_level = 0.0;
            status.partial_transcript.clear();
        });
    }

    /// The wake-up of the loop's clock: the output level of what plays, and the watch over the
    /// microphone, checked once a beat (a third of the limit). A wake that comes two beats late or
    /// more is the process that did not run (a stop in a debugger, a suspension, a loop that was
    /// busy), not the microphone's silence: it starts the count again, in full. The cost is that a
    /// loop whose every wake is that late never ends for a dead microphone; its thread is not
    /// blocked for seconds on end in this design (what takes time runs on threads of its own), and
    /// a loop that is would show it in the pane before it showed a dead microphone.
    pub(crate) fn tick(&mut self) {
        self.update_output();
        let now = self.clock.now_ms();
        self.last_tick_ms = now;
        let beat = (self.watchdog_ms / 3).max(1);
        if now - self.last_watch_ms < beat {
            return;
        }
        // On time is a beat after the last wake; more than two beats is late.
        let late = now - self.last_watch_ms > 2 * beat;
        self.last_watch_ms = now;
        if late {
            // The count starts again: a full limit from now, not from the last buffer that came
            // before the process stopped.
            if self.stamp.last().is_some() {
                self.stamp.mark(now);
            } else {
                self.started_ms = now;
            }
            if let Speaking::Playing { started_ms, .. } = &mut self.speaking {
                *started_ms = now;
            }
        } else {
            self.check_audio_flows(now);
            self.check_playback_flows(now);
        }
    }

    /// The wake-up of the clock, when events came faster than it and it is due.
    pub(crate) fn tick_if_due(&mut self) {
        if self.clock.now_ms() - self.last_tick_ms >= self.next_wake_ms() {
            self.tick();
            self.notify();
        }
    }

    /// How long the loop may sleep before it must wake: the output level is read as often as the
    /// stage draws while a sentence plays.
    pub(crate) fn next_wake_ms(&self) -> i64 {
        let beat = (self.watchdog_ms / 3).max(1);
        if matches!(self.speaking, Speaking::Playing { .. }) {
            beat.min(soyeht_protocol::client_policy::VOICE_OUTPUT_TICK_MS as i64)
        } else {
            beat
        }
    }

    // Microphone

    /// Microphone samples, 16 kHz mono, in order: framed and read, then given to the turn machine
    /// and, while a turn is heard, to its recognizer.
    fn feed(&mut self, samples: &[f32]) {
        if self.machine.phase() == VoiceTurnPhase::Off {
            return;
        }
        let result = self.front_end.process(samples);
        if let Some(error) = result.failure {
            self.fail(error.to_string());
        }
        for frame in result.frames {
            self.mic_ms = frame.at;
            self.publish(|status| status.input_level = frame.level);
            self.send(VoiceTurnInput::Frame {
                probability: frame.probability,
            });
            self.feed_recognizer(frame.end);
        }
    }

    fn feed_recognizer(&mut self, until: usize) {
        if !self.feeding {
            return;
        }
        let audio = self.front_end.between(self.fed_until, until);
        self.fed_until = until.max(self.fed_until);
        if let Some(recognizer) = self.recognizer.as_mut() {
            recognizer.feed(&audio);
        }
    }

    // The person's turn

    fn send(&mut self, input: VoiceTurnInput<'_>) {
        // A turn, or a probe, whose recognizer was asked for its final text and has not given it by
        // the time the machine gives up on it is lost: the person is told, not left to wonder. Not
        // when the same actions send the words the turn had (a partial text taken as the final one).
        let waiting = self.finishing
            && matches!(
                self.machine.phase(),
                VoiceTurnPhase::Finalizing | VoiceTurnPhase::Probing | VoiceTurnPhase::ProbingWait
            )
            && matches!(input, VoiceTurnInput::Frame { .. });
        let from_transcript = matches!(input, VoiceTurnInput::Transcript { .. });
        let actions = self.machine.handle(input, self.mic_ms);
        let dropped = actions.iter().any(|action| {
            matches!(
                action,
                VoiceTurnAction::DiscardTurn | VoiceTurnAction::DropProbe
            )
        });
        let sent = actions
            .iter()
            .any(|action| matches!(action, VoiceTurnAction::Submit { .. }));
        if waiting && dropped && !sent {
            self.fail(RECOGNIZER_TOO_SLOW.to_owned());
        }
        let suppress_cancel = from_transcript && self.probe_awaiting_answer;
        for action in actions {
            if suppress_cancel
                && matches!(
                    action,
                    VoiceTurnAction::CancelReply | VoiceTurnAction::StopPlayback
                )
            {
                continue;
            }
            self.perform(action);
        }
        let phase = self.machine.phase();
        let active_probe = self.machine.is_voiced() || self.is_probing();
        if self.awaiting_answer && active_probe {
            self.probe_awaiting_answer = true;
        } else if !active_probe {
            self.probe_awaiting_answer = false;
        }
        self.publish(|status| {
            status.phase = phase;
            status.state = phase.state();
        });
        self.pump();
    }

    fn perform(&mut self, action: VoiceTurnAction) {
        match action {
            VoiceTurnAction::StartTurn { from_ms } => self.begin_recognition(from_ms, false),
            VoiceTurnAction::ProbeInterruption { from_ms } => self.begin_recognition(from_ms, true),
            VoiceTurnAction::CheckEndOfTurn { id } => self.check_end_of_turn(id),
            VoiceTurnAction::FinalizeTurn | VoiceTurnAction::FinishProbe => {
                self.finish_recognizer();
            }
            VoiceTurnAction::DiscardTurn | VoiceTurnAction::DropProbe => self.cancel_recognition(),
            VoiceTurnAction::Submit { text, interrupted } => self.submit(text, interrupted),
            VoiceTurnAction::CancelReply => self.cancel_reply(),
            VoiceTurnAction::StopPlayback => self.stop_playback(),
        }
    }

    fn begin_recognition(&mut self, from_ms: i64, probe: bool) {
        self.cancel_recognition();
        self.last_partial.clear();
        if probe {
            self.recognizer_failed_in_turn = false;
        } else {
            let carried = self.machine.carried().to_owned();
            let from_waiting = self.publish(|status| {
                status.partial_transcript = carried;
                let waiting = status.phase == VoiceTurnPhase::Waiting;
                if waiting {
                    status.clear_failure();
                }
                waiting
            });
            if from_waiting {
                self.speaker_failed = false;
                self.recognizer_failed_in_turn = false;
            }
        }
        let id = self.recognition;
        let mailbox = self.mailbox.clone();
        let events =
            RecognitionSink::new(move |event| mailbox.post(Event::Recognition { id, event }));
        match self.recognizing.start(&self.session, events) {
            Ok(recognizer) => {
                self.recognizer = Some(recognizer);
                self.feeding = true;
                let from = usize::try_from(from_ms.max(0)).unwrap_or(0) * SAMPLE_RATE / 1_000;
                self.fed_until = from;
            }
            Err(error) => self.fail(error.0),
        }
    }

    fn cancel_recognition(&mut self) {
        if let Some(mut recognizer) = self.recognizer.take() {
            recognizer.cancel();
        }
        self.feeding = false;
        self.finishing = false;
        self.recognition += 1;
    }

    /// The turn, or the probe, is over: the recognizer stops listening and gives its final text. When
    /// it has none to give, the text it had is the final one.
    fn finish_recognizer(&mut self) {
        self.feeding = false;
        match self.recognizer.as_mut() {
            Some(recognizer) => {
                recognizer.finish();
                self.finishing = true;
                if let Some(ms) = recognizer.final_wait_ms() {
                    self.machine.finalize_wait(ms);
                }
            }
            None => {
                let text = self.last_partial.clone();
                self.send(VoiceTurnInput::Transcript {
                    text: &text,
                    is_final: true,
                });
            }
        }
    }

    fn recognized(&mut self, id: u64, event: SpeechEvent) {
        if id != self.recognition {
            return;
        }
        match event {
            SpeechEvent::Partial(text) => self.hear(&text, false, false),
            SpeechEvent::Final(text) => self.hear(&text, true, false),
            SpeechEvent::Failed(reason) => {
                self.fail(reason);
                if self.recognizer_failed_in_turn
                    && matches!(
                        self.machine.phase(),
                        VoiceTurnPhase::Hearing | VoiceTurnPhase::Deciding
                    )
                {
                    self.cancel_recognition();
                    return;
                }
                self.recognizer_failed_in_turn = true;
                let text = self.last_partial.clone();
                self.hear(&text, true, true);
            }
        }
    }

    /// What the recognizer heard. While it listens to someone talking over the avatar, that is
    /// mostly the avatar's own voice, so it is shown only once it has taken the turn.
    fn hear(&mut self, text: &str, is_final: bool, failed: bool) {
        self.last_partial = text.to_owned();
        if is_final {
            self.cancel_recognition();
        }
        let probing = self.is_probing();
        if !probing {
            let transcript = joined(self.machine.carried(), text);
            self.publish(|status| status.partial_transcript = transcript);
        }
        self.send(VoiceTurnInput::Transcript { text, is_final });
        if probing && self.machine.phase() == VoiceTurnPhase::Hearing {
            let carried = self.machine.carried();
            let shown = if carried.is_empty() { text } else { carried }.to_owned();
            if !failed {
                self.speaker_failed = false;
            }
            self.publish(|status| {
                status.partial_transcript = shown;
                if !failed {
                    status.clear_failure();
                }
            });
        }
    }

    fn check_end_of_turn(&mut self, id: u64) {
        self.end_of_turn_epoch += 1;
        let epoch = self.end_of_turn_epoch;
        let window = self.front_end.window();
        let (model, mailbox) = (self.end_of_turn.clone(), self.mailbox.clone());
        let failed = mailbox.clone();
        let started = self.spawner.spawn(Box::new(move || {
            let result = guarded("end_of_turn", || model.is_complete(&window))
                .unwrap_or_else(|| Err(ModelError::Prediction(END_OF_TURN_PANICKED.to_owned())));
            mailbox.post(Event::EndOfTurn { epoch, id, result });
        }));
        if !started {
            let reason = END_OF_TURN_THREAD_FAILED.to_owned();
            failed.post(Event::EndOfTurn {
                epoch,
                id,
                result: Err(ModelError::Prediction(reason)),
            });
        }
    }

    /// The model's answer; one that cannot answer ends the turn at the pause, and says so.
    fn end_of_turn_answer(&mut self, epoch: u64, id: u64, result: Result<bool, ModelError>) {
        if epoch != self.end_of_turn_epoch {
            return;
        }
        let complete = match result {
            Ok(complete) => complete,
            Err(error) => {
                self.fail(error.to_string());
                true
            }
        };
        self.send(VoiceTurnInput::EndOfTurn { id, complete });
    }

    fn submit(&mut self, text: String, interrupted: bool) {
        let heard = if interrupted {
            self.heard_on_interruption.take()
        } else {
            None
        };
        self.heard_on_interruption = None;
        self.played.clear();
        self.awaiting_reply = true;
        (self.hooks.on_turn)(VoiceTurn {
            text,
            heard_of_interrupted_reply: heard,
        });
    }
}
