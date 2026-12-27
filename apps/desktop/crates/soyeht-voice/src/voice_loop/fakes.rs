//! The fakes of the loop's tests: a manual clock, workers that run when the test says, and a model that
//! reads a level the test sets.

use super::core::{Clock, Event, LoopCore, Spawn};
use super::*;
use crate::front_end::{FRAME_SAMPLES, ModelError, SilenceEndOfTurn};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::Receiver;

pub(super) struct ManualClock(pub(super) AtomicI64);

impl Clock for ManualClock {
    fn now_ms(&self) -> i64 {
        self.0.load(Ordering::Relaxed)
    }
}

/// Work runs on the spot, or waits until the test lets it.
#[derive(Default)]
pub(super) struct Workers {
    pub(super) queued: Mutex<Vec<Box<dyn FnOnce() + Send>>>,
    pub(super) deferred: AtomicBool,
    pub(super) refuse: AtomicBool,
}

impl Spawn for Workers {
    fn spawn(&self, work: Box<dyn FnOnce() + Send>) -> bool {
        if self.refuse.load(Ordering::Relaxed) {
            return false;
        }
        if self.deferred.load(Ordering::Relaxed) {
            self.queued.lock().unwrap().push(work);
        } else {
            work();
        }
        true
    }
}

#[derive(Default)]
pub(super) struct MicState {
    pub(super) started: usize,
    pub(super) stopped: usize,
    pub(super) sink: Option<MicSink>,
    /// What the microphone says when it is asked to start, instead of starting.
    pub(super) fail_to_start: Option<AudioError>,
}

pub(super) struct FakeMic(pub(super) Arc<Mutex<MicState>>);

impl Microphone for FakeMic {
    fn start(&mut self, sink: MicSink) -> Result<(), AudioError> {
        let mut state = self.0.lock().unwrap();
        if let Some(error) = state.fail_to_start {
            return Err(error);
        }
        state.started += 1;
        state.sink = Some(sink);
        Ok(())
    }

    fn stop(&mut self) {
        self.0.lock().unwrap().stopped += 1;
    }
}

#[derive(Default)]
pub(super) struct SpeakerState {
    pub(super) played: Vec<Arc<SynthesizedSpeech>>,
    pub(super) done: Vec<PlaybackDone>,
    pub(super) stopped: usize,
    pub(super) position: f64,
    pub(super) fail_to_play: Option<AudioError>,
    /// Simulated time spent opening the device inside `play()`, in milliseconds.
    pub(super) play_delay_ms: i64,
    pub(super) clock: Option<Arc<ManualClock>>,
}

pub(super) struct FakeSpeaker(pub(super) Arc<Mutex<SpeakerState>>);

impl Speaker for FakeSpeaker {
    fn play(
        &mut self,
        speech: Arc<SynthesizedSpeech>,
        done: PlaybackDone,
    ) -> Result<(), AudioError> {
        let mut state = self.0.lock().unwrap();
        if state.play_delay_ms > 0
            && let Some(clock) = &state.clock
        {
            clock.0.fetch_add(state.play_delay_ms, Ordering::Relaxed);
        }
        if let Some(error) = state.fail_to_play {
            return Err(error);
        }
        state.played.push(speech);
        state.done.push(done);
        Ok(())
    }

    fn stop(&mut self) {
        let mut state = self.0.lock().unwrap();
        state.stopped += 1;
        state.done.clear();
    }

    fn position(&self) -> f64 {
        self.0.lock().unwrap().position
    }
}

#[derive(Default)]
pub(super) struct RecognizerState {
    pub(super) fed: Vec<f32>,
    pub(super) finished: bool,
    pub(super) cancelled: bool,
    /// What `final_wait_ms` answers.
    pub(super) final_wait: Option<i64>,
}

pub(super) struct FakeRecognizer(pub(super) Arc<Mutex<RecognizerState>>);

impl SpeechRecognizer for FakeRecognizer {
    fn feed(&mut self, samples: &[f32]) {
        self.0.lock().unwrap().fed.extend_from_slice(samples);
    }

    fn finish(&mut self) {
        self.0.lock().unwrap().finished = true;
    }

    fn cancel(&mut self) {
        self.0.lock().unwrap().cancelled = true;
    }

    fn final_wait_ms(&self) -> Option<i64> {
        self.0.lock().unwrap().final_wait
    }
}

#[derive(Default)]
pub(super) struct Recognizers {
    pub(super) made: Vec<(Arc<Mutex<RecognizerState>>, RecognitionSink)>,
    pub(super) refuse: Option<Authorization>,
}

pub(super) struct FakeRecognizing(pub(super) Arc<Mutex<Recognizers>>);

impl SpeechRecognizing for FakeRecognizing {
    fn authorize(&mut self) -> Authorization {
        self.0
            .lock()
            .unwrap()
            .refuse
            .clone()
            .unwrap_or(Authorization::Authorized)
    }

    fn start(
        &mut self,
        _session: &SpeechSession,
        events: RecognitionSink,
    ) -> Result<Box<dyn SpeechRecognizer>, SpeechError> {
        let state = Arc::new(Mutex::new(RecognizerState::default()));
        self.0.lock().unwrap().made.push((state.clone(), events));
        Ok(Box::new(FakeRecognizer(state)))
    }
}

#[derive(Default)]
pub(super) struct FakeVoice {
    pub(super) spoken: Mutex<Vec<String>>,
    pub(super) fail_on: Mutex<Option<String>>,
    pub(super) fail_all: AtomicBool,
    pub(super) silent_on: Mutex<Option<String>>,
    /// The sentence this voice panics on.
    pub(super) panic_on: Mutex<Option<String>>,
    /// Samples per synthesized sentence; 0 uses one second at 16 kHz.
    pub(super) sample_count: AtomicUsize,
}

impl SpeechSynthesizing for FakeVoice {
    fn synthesize(
        &self,
        sentence: &str,
        _cancel: &CancelToken,
    ) -> Result<SynthesizedSpeech, SpeechError> {
        self.spoken.lock().unwrap().push(sentence.to_owned());
        if self.panic_on.lock().unwrap().as_deref() == Some(sentence) {
            panic!("a voice panicked");
        }
        if self.fail_all.load(Ordering::Relaxed)
            || self.fail_on.lock().unwrap().as_deref() == Some(sentence)
        {
            return Err(SpeechError("scripted".to_owned()));
        }
        if self.silent_on.lock().unwrap().as_deref() == Some(sentence) {
            return Ok(SynthesizedSpeech {
                samples: Vec::new(),
                sample_rate: 16_000,
                timings: Vec::new(),
            });
        }
        let count = self.sample_count.load(Ordering::Relaxed);
        let samples = vec![0.1; if count == 0 { 16_000 } else { count }];
        Ok(SynthesizedSpeech {
            samples,
            sample_rate: 16_000,
            timings: Vec::new(),
        })
    }
}

/// The voice-activity model of a test: every frame reads the level the test set.
pub(super) struct ScriptedActivity(pub(super) Arc<AtomicU32>);

impl VoiceActivity for ScriptedActivity {
    fn probability(&mut self, _frame: &[f32]) -> Result<f64, ModelError> {
        Ok(f64::from(self.0.load(Ordering::Relaxed)) / 1_000.0)
    }

    fn reset(&mut self) {}
}

pub(super) struct ScriptedEndOfTurn {
    pub(super) complete: AtomicBool,
    pub(super) fails: AtomicBool,
    pub(super) panics: AtomicBool,
}

impl EndOfTurn for ScriptedEndOfTurn {
    fn is_complete(&self, _audio: &[f32]) -> Result<bool, ModelError> {
        if self.panics.load(Ordering::Relaxed) {
            panic!("a model panicked");
        }
        if self.fails.load(Ordering::Relaxed) {
            return Err(ModelError::Prediction("scripted".to_owned()));
        }
        Ok(self.complete.load(Ordering::Relaxed))
    }
}

pub(super) struct Rig {
    pub(super) core: LoopCore,
    pub(super) events: Receiver<Event>,
    pub(super) mailbox: Mailbox,
    pub(super) status: Arc<Mutex<LoopStatus>>,
    pub(super) clock: Arc<ManualClock>,
    pub(super) workers: Arc<Workers>,
    pub(super) mic: Arc<Mutex<MicState>>,
    pub(super) speaker: Arc<Mutex<SpeakerState>>,
    pub(super) recognizers: Arc<Mutex<Recognizers>>,
    pub(super) voice: Arc<FakeVoice>,
    pub(super) level: Arc<AtomicU32>,
    pub(super) turns: Arc<Mutex<Vec<VoiceTurn>>>,
    pub(super) cancelled: Arc<AtomicUsize>,
    /// How many times the pane was asked for a redraw.
    pub(super) changes: Arc<AtomicUsize>,
}

impl Rig {
    pub(super) fn new() -> Self {
        let turn = VoiceTurnConfig::default();
        Self::with(turn, Arc::new(SilenceEndOfTurn))
    }

    /// A rig whose loop was started.
    pub(super) fn started() -> Self {
        Self::started_with(VoiceTurnConfig::default(), Arc::new(SilenceEndOfTurn))
    }

    pub(super) fn started_with(turn: VoiceTurnConfig, end_of_turn: Arc<dyn EndOfTurn>) -> Self {
        let mut rig = Self::with(turn, end_of_turn);
        rig.start().unwrap();
        rig
    }

    pub(super) fn with(turn: VoiceTurnConfig, end_of_turn: Arc<dyn EndOfTurn>) -> Self {
        // The fake never delivers a buffer unless a test says so: the real start deadline must
        // not end the loop of a test that does not look at it.
        Self::build(turn, end_of_turn, 3_600_000)
    }

    pub(super) fn build(
        turn: VoiceTurnConfig,
        end_of_turn: Arc<dyn EndOfTurn>,
        first_buffer_ms: i64,
    ) -> Self {
        let (mailbox, events) = Mailbox::new();
        let mic: Arc<Mutex<MicState>> = Arc::default();
        let speaker: Arc<Mutex<SpeakerState>> = Arc::default();
        let recognizers: Arc<Mutex<Recognizers>> = Arc::default();
        let voice = Arc::new(FakeVoice::default());
        let level = Arc::new(AtomicU32::new(0));
        let (turns, cancelled): (Arc<Mutex<Vec<VoiceTurn>>>, Arc<AtomicUsize>) =
            (Arc::default(), Arc::default());
        let (sink_turns, sink_cancelled) = (turns.clone(), cancelled.clone());
        let changes: Arc<AtomicUsize> = Arc::default();
        let sink_changes = changes.clone();
        let status = Arc::new(Mutex::new(LoopStatus::default()));
        let clock = Arc::new(ManualClock(AtomicI64::new(0)));
        speaker.lock().unwrap().clock = Some(clock.clone());
        let workers = Arc::new(Workers::default());
        let mut options = VoiceLoopOptions::half_duplex();
        options.turn = turn;
        options.first_buffer_ms = first_buffer_ms;
        let core = LoopCore::new(
            VoicePorts {
                microphone: Box::new(FakeMic(Arc::clone(&mic))),
                speaker: Box::new(FakeSpeaker(Arc::clone(&speaker))),
                recognizing: Box::new(FakeRecognizing(recognizers.clone())),
                synthesizer: voice.clone(),
                activity: Box::new(ScriptedActivity(level.clone())),
                end_of_turn,
            },
            options,
            VoiceHooks {
                on_turn: Box::new(move |turn| sink_turns.lock().unwrap().push(turn)),
                on_cancel_reply: Box::new(move || {
                    sink_cancelled.fetch_add(1, Ordering::Relaxed);
                }),
                on_change: Box::new(move || {
                    sink_changes.fetch_add(1, Ordering::Relaxed);
                }),
            },
            clock.clone(),
            workers.clone(),
            mailbox.clone(),
            status.clone(),
        );
        Self {
            core,
            events,
            mailbox,
            status,
            clock,
            workers,
            mic,
            speaker,
            recognizers,
            voice,
            level,
            turns,
            cancelled,
            changes,
        }
    }

    /// The loop handles what the workers and the devices posted, until nothing is left.
    pub(super) fn pump(&mut self) {
        while let Ok(event) = self.events.try_recv() {
            self.core.handle(event);
        }
    }

    pub(super) fn start(&mut self) -> Result<(), VoiceLoopError> {
        self.start_as(true)
    }

    pub(super) fn start_as(&mut self, listening: bool) -> Result<(), VoiceLoopError> {
        let result = self.core.begin(listening, 0);
        self.core.notify();
        self.pump();
        result
    }

    /// `frames` frames of audio the voice model reads as `level`.
    pub(super) fn hear(&mut self, frames: usize, level: f64) {
        self.level
            .store((level * 1_000.0) as u32, Ordering::Relaxed);
        // What the microphone's own thread does.
        let sink = self.mic.lock().unwrap().sink.clone().unwrap();
        sink.samples(vec![0.0; frames * FRAME_SAMPLES]);
        self.pump();
    }

    pub(super) fn phase(&self) -> VoiceTurnPhase {
        self.status.lock().unwrap().phase
    }

    pub(super) fn failure(&self) -> Option<String> {
        self.status.lock().unwrap().failure.clone()
    }

    pub(super) fn recognizer(&self) -> Arc<Mutex<RecognizerState>> {
        self.recognizers
            .lock()
            .unwrap()
            .made
            .last()
            .unwrap()
            .0
            .clone()
    }

    pub(super) fn recognized(&mut self, event: SpeechEvent) {
        let sink = self
            .recognizers
            .lock()
            .unwrap()
            .made
            .last()
            .unwrap()
            .1
            .clone();
        sink.send(event);
        self.pump();
    }

    pub(super) fn replied(&mut self, markdown: &str, is_final: bool, id: &str) {
        self.mailbox.reply(markdown, is_final, id);
        self.pump();
    }

    /// Two messages of the avatar, whole, one after the other.
    pub(super) fn two_messages(&mut self) {
        self.replied("First message here, long enough.", true, "a");
        self.replied("Second message here, long enough.", true, "b");
    }

    pub(super) fn finish_playback(&mut self) {
        let done = self.speaker.lock().unwrap().done.remove(0);
        done.finish(Ok(()));
        self.pump();
    }

    pub(super) fn played(&self) -> usize {
        self.speaker.lock().unwrap().played.len()
    }

    pub(super) fn turns(&self) -> Vec<VoiceTurn> {
        self.turns.lock().unwrap().clone()
    }

    /// The person talks, the recognizer has heard `words` so far, and they pause long enough for the
    /// end of the turn.
    pub(super) fn talk_then_pause(&mut self, words: &str) {
        self.hear(3, 0.9);
        self.recognized(SpeechEvent::Partial(words.to_owned()));
        self.hear(11, 0.1);
    }

    /// A whole turn up to the person's words being sent: speech, a pause, the recognizer's final.
    pub(super) fn say(&mut self, words: &str) {
        self.hear(3, 0.9);
        self.hear(8, 0.9);
        self.recognized(SpeechEvent::Partial(words.to_owned()));
        self.hear(11, 0.1);
        assert_eq!(self.phase(), VoiceTurnPhase::Finalizing);
        self.recognized(SpeechEvent::Final(words.to_owned()));
    }
}

/// The fake devices of a loop that runs on its own thread, and the handles a test reads them through.
pub(super) struct Fakes {
    pub(super) voice: Arc<FakeVoice>,
    pub(super) mic: Arc<Mutex<MicState>>,
    pub(super) speaker: Arc<Mutex<SpeakerState>>,
    pub(super) recognizers: Arc<Mutex<Recognizers>>,
    pub(super) level: Arc<AtomicU32>,
}

impl Fakes {
    pub(super) fn new() -> Self {
        Self {
            voice: Arc::default(),
            mic: Arc::default(),
            speaker: Arc::default(),
            recognizers: Arc::default(),
            level: Arc::default(),
        }
    }

    /// The ports of the loop, over the fakes.
    pub(super) fn ports(&self) -> VoicePorts {
        VoicePorts {
            microphone: Box::new(FakeMic(self.mic.clone())),
            speaker: Box::new(FakeSpeaker(self.speaker.clone())),
            recognizing: Box::new(FakeRecognizing(self.recognizers.clone())),
            synthesizer: self.voice.clone(),
            activity: Box::new(ScriptedActivity(self.level.clone())),
            end_of_turn: Arc::new(SilenceEndOfTurn),
        }
    }
}

/// Hooks that tell the test only that something changed.
pub(super) fn hooks_that_notice(on_change: impl FnMut() + Send + 'static) -> VoiceHooks {
    VoiceHooks {
        on_turn: Box::new(|_| {}),
        on_cancel_reply: Box::new(|| {}),
        on_change: Box::new(on_change),
    }
}
