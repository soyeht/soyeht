//! The voice loop of an avatar pane over devices the system holds (contract 20, section 7): what
//! the pane shows and when, and that nothing piles up behind a held call. The devices, the line
//! and its deadline are the test's; no system audio is asked for anything.

use crate::line::testing::*;
use crate::line::{AudioLine, OpenStream};
use crate::{CpalMicrophone, CpalSpeaker};
use soyeht_voice::{
    AudioError, Authorization, CancelToken, Conversation, Cutoff, EnergyVoiceActivity, Face, Look,
    LoopSession, MicSink, Microphone, RecognitionSink, SessionConfig, SessionFactory,
    SilenceEndOfTurn, SpeechError, SpeechRecognizer, SpeechRecognizing, SpeechSession,
    SpeechSynthesizing, SynthesizedSpeech, VoiceLoopOptions, VoicePorts, VoiceSession,
    VoiceTurnPhase, Wake,
};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};

/// A recognizer that is there and hears nothing. It lives as long as its loop's ports do.
struct Deaf {
    /// The loops whose ports are alive, this one counted.
    alive: Arc<AtomicUsize>,
}

impl Drop for Deaf {
    fn drop(&mut self) {
        self.alive.fetch_sub(1, Ordering::Relaxed);
    }
}

impl SpeechRecognizing for Deaf {
    fn authorize(&mut self) -> Authorization {
        Authorization::Authorized
    }

    fn start(
        &mut self,
        _: &SpeechSession,
        _: RecognitionSink,
    ) -> Result<Box<dyn SpeechRecognizer>, SpeechError> {
        Err(SpeechError("This recognizer hears nothing.".to_owned()))
    }
}

struct Tone(Arc<AtomicUsize>);

impl SpeechSynthesizing for Tone {
    fn synthesize(&self, _: &str, _: &CancelToken) -> Result<SynthesizedSpeech, SpeechError> {
        self.0.fetch_add(1, Ordering::Relaxed);
        Ok(SynthesizedSpeech {
            samples: vec![0.1; 8],
            sample_rate: 8,
            timings: Vec::new(),
        })
    }
}

/// The system's calls that a test holds, each once.
#[derive(Default)]
struct Holds {
    open_microphone: Option<Held>,
    play_microphone: Option<Held>,
    open_speaker: Option<Held>,
}

/// The devices of every loop of a test, on one line.
#[derive(Clone)]
struct Devices {
    line: Arc<AudioLine>,
    calls: Calls,
    holds: Arc<Mutex<Holds>>,
    /// The sink of every microphone that was asked for, in order.
    sinks: Arc<Mutex<Vec<MicSink>>>,
    /// How many loops have ports that are alive.
    loops: Arc<AtomicUsize>,
    synthesized: Arc<AtomicUsize>,
}

impl Devices {
    fn new(holds: Holds) -> (Self, Clock) {
        let (line, clock) = line();
        let devices = Self {
            line,
            calls: Calls::default(),
            holds: Arc::new(Mutex::new(holds)),
            sinks: Arc::default(),
            loops: Arc::default(),
            synthesized: Arc::default(),
        };
        (devices, clock)
    }

    fn loops_alive(&self) -> usize {
        self.loops.load(Ordering::Relaxed)
    }

    fn microphone(&self, sink: MicSink, cutoff: Cutoff) -> Result<OpenStream, AudioError> {
        let held = self.holds.lock().unwrap().open_microphone.take();
        let held_play = self.holds.lock().unwrap().play_microphone.take();
        self.sinks.lock().unwrap().push(sink);
        let (made, played) = (self.calls.clone(), self.calls.clone());
        self.line.open(
            AudioError::NoInput,
            move || !cutoff.is_cut(),
            move || {
                made.note("make mic");
                if let Some(held) = held {
                    held.wait();
                }
                Ok(FakeStream::new("mic", &made))
            },
            move |_| {
                played.note("play mic");
                if let Some(held) = held_play {
                    held.wait();
                }
                Ok(())
            },
        )
    }

    fn speaker(&self, player: Arc<crate::playback::Player>) -> Result<OpenStream, AudioError> {
        let open = self.holds.lock().unwrap().open_speaker.take();
        let calls = self.calls.clone();
        self.line.open(
            AudioError::NoOutput,
            || true,
            move || {
                calls.note("make speaker");
                if let Some(held) = open {
                    held.wait();
                }
                player.set_rate(8);
                Ok(FakeStream::new("speaker", &calls))
            },
            |_| Ok(()),
        )
    }

    /// The microphone of the app over these devices.
    fn cpal_microphone(&self) -> CpalMicrophone {
        let own = self.clone();
        CpalMicrophone::on(Box::new(move |sink, cutoff| own.microphone(sink, cutoff)))
    }

    fn session(&self, wake: &Wake) -> LoopSession {
        let devices = self.clone();
        let ports = move || {
            let speaker = devices.clone();
            devices.loops.fetch_add(1, Ordering::Relaxed);
            Ok(VoicePorts {
                microphone: Box::new(devices.cpal_microphone()),
                speaker: Box::new(CpalSpeaker::on(Box::new(move |player| {
                    speaker.speaker(player)
                }))),
                recognizing: Box::new(Deaf {
                    alive: Arc::clone(&devices.loops),
                }),
                synthesizer: Arc::new(Tone(Arc::clone(&devices.synthesized))),
                activity: Box::new(EnergyVoiceActivity::default()),
                end_of_turn: Arc::new(SilenceEndOfTurn),
            })
        };
        let mut options = VoiceLoopOptions::half_duplex();
        // The fake microphone delivers nothing: the watch over it is not what is tested here.
        options.watchdog_ms = i64::MAX / 4;
        options.first_buffer_ms = i64::MAX / 4;
        LoopSession::spawn(ports, options, wake).unwrap()
    }
}

fn wake() -> Wake {
    Arc::new(|| {})
}

/// The window looks at a pane with nothing in it, read or not yet.
fn look(conversation: &RefCell<Conversation>, current: bool) {
    let config = SessionConfig::default();
    drop(conversation.borrow_mut().observe(Look {
        messages: &[],
        current,
        epoch: 0,
        active_prompt: None,
        queued_prompts: false,
        awaiting_answer: false,
        config: &config,
    }));
}

/// The devices of a test whose first open of one of them the system holds.
fn holding(device: AudioError) -> (Devices, Clock, Hold) {
    let (system, held) = hold();
    let mut holds = Holds::default();
    if device == AudioError::NoInput {
        holds.open_microphone = Some(held);
    } else {
        holds.open_speaker = Some(held);
    }
    let (devices, clock) = Devices::new(holds);
    (devices, clock, system)
}

/// A loop on these devices, started with `start` and waiting for what comes next.
fn waiting(devices: &Devices, start: fn(&mut LoopSession) -> Result<(), String>) -> LoopSession {
    let mut session = devices.session(&wake());
    start(&mut session).unwrap();
    eventually(|| session.phase() == VoiceTurnPhase::Waiting);
    session
}

/// A sink, and how many frames have reached its listener.
fn counting_sink() -> (MicSink, Arc<AtomicUsize>) {
    let heard = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&heard);
    let sink = MicSink::new(
        move |_| {
            count.fetch_add(1, Ordering::Relaxed);
        },
        |_| {},
    );
    (sink, heard)
}

#[test]
fn a_microphone_refused_while_the_system_starts_it_delivers_nothing_more() {
    let (system, held) = hold();
    let (devices, clock) = Devices::new(Holds {
        play_microphone: Some(held),
        ..Holds::default()
    });
    let (sink, heard) = counting_sink();
    let mut microphone = devices.cpal_microphone();
    let (answer, answered) = mpsc::channel();
    let theirs = sink.clone();
    std::thread::spawn(move || answer.send(microphone.start(theirs)));
    system.entered();
    // The stream records from inside the call that starts it.
    sink.samples(vec![0.0]);
    assert_eq!(heard.load(Ordering::Relaxed), 1);
    clock.next().expire();
    let started = answered.recv_timeout(patience()).expect("an answer");
    assert_eq!(started, Err(AudioError::NoInput));
    sink.samples(vec![0.0]);
    assert_eq!(heard.load(Ordering::Relaxed), 1);
    system.release();
    eventually(|| devices.calls.count("close mic") == 1);
}

#[test]
fn a_held_microphone_stops_at_once_and_pressing_again_does_not_pile_up() {
    let (devices, clock, system) = holding(AudioError::NoInput);
    let made = devices.clone();
    let factory: SessionFactory = Rc::new(move |_, wake| Box::new(made.session(&wake)));
    let conversation = RefCell::new(Conversation::new(Some(factory), wake(), false));
    let press = || {
        drop(conversation.borrow_mut().toggle_voice());
        look(&conversation, true);
    };
    press();
    system.entered();
    let start = clock.next();
    // The loop's thread waits for the device, not the one that draws the window.
    assert_eq!(start.thread, "soyeht-voice-loop");
    // Stopped while the system still holds the open, and before the deadline.
    press();
    assert!(!conversation.borrow().voice_on());
    assert_eq!(conversation.borrow().face(), Face::Idle);
    start.expire();
    eventually(|| devices.loops_alive() == 0);

    let no_microphone = AudioError::NoInput.to_string();
    for _ in 0..10 {
        press();
        eventually(|| {
            look(&conversation, true);
            !conversation.borrow().voice_on()
        });
        assert_eq!(conversation.borrow().notice(), Some(no_microphone.as_str()));
    }
    assert_eq!(devices.calls.count("make mic"), 1);
    assert!(clock.none(), "a refused start waited for the system");
    eventually(|| devices.loops_alive() == 0);

    system.release();
    eventually(|| devices.calls.count("close mic") == 1);
    assert_eq!(devices.calls.count("play mic"), 0);
}

#[test]
fn a_held_loudspeaker_is_told_and_the_turn_goes_on_without_a_word_of_speaking() {
    let (devices, clock, system) = holding(AudioError::NoOutput);
    let mut session = waiting(&devices, VoiceSession::listen);
    clock.next();
    session.reply_updated(
        "The first sentence of this reply is here. And the second sentence follows it.",
        true,
        "m1",
    );
    system.entered();
    let start = clock.next();
    // The avatar does not speak before the loudspeaker has started the sentence.
    assert_eq!(session.phase(), VoiceTurnPhase::Waiting);
    assert!(session.heard().is_none());
    start.expire();
    eventually(|| session.failure() == Some(AudioError::NoOutput.to_string()));
    assert_eq!(session.phase(), VoiceTurnPhase::Waiting);
    // The rest of the reply is dropped: the system is asked once.
    assert_eq!(devices.calls.count("make speaker"), 1);
    assert!(clock.none());

    // The system lets go: the voice goes on with the next reply.
    system.release();
    idle(&devices.line);
    session.reply_updated("And this is the reply that comes after it.", true, "m2");
    clock.next();
    eventually(|| session.phase() == VoiceTurnPhase::Playing);
}

#[test]
fn reading_aloud_ends_when_the_system_holds_the_loudspeaker() {
    let (devices, clock, system) = holding(AudioError::NoOutput);
    let mut session = waiting(&devices, VoiceSession::speak_only);
    session.reply_updated("A reply whose loudspeaker the system holds.", true, "m1");
    system.entered();
    clock.next().expire();
    // The loop's thread tells the end and its reason one after the other.
    eventually(|| session.failure() == Some(AudioError::NoOutput.to_string()));
    eventually(|| session.phase() == VoiceTurnPhase::Off);
    system.release();
}

#[test]
fn stop_closes_the_microphone_while_the_loop_waits_on_a_held_loudspeaker() {
    let (devices, clock, system) = holding(AudioError::NoOutput);
    let mut session = waiting(&devices, VoiceSession::listen);
    clock.next();
    session.reply_updated("A reply whose loudspeaker the system holds.", true, "m1");
    system.entered();
    // The loop's thread waits for the loudspeaker, and its deadline never passes in this test.
    let _start = clock.next();
    assert_eq!(devices.calls.count("close mic"), 0);
    session.stop();
    eventually(|| devices.calls.count("close mic") == 1);
    assert!(devices.sinks.lock().unwrap()[0].cutoff().is_cut());
    system.release();
}

#[test]
fn stop_closes_the_microphone_while_another_pane_waits_on_a_held_one() {
    let (devices, clock) = Devices::new(Holds::default());
    let mut first = waiting(&devices, VoiceSession::listen);
    clock.next();
    let (system, held) = hold();
    devices.holds.lock().unwrap().open_microphone = Some(held);
    let mut second = devices.session(&wake());
    second.listen().unwrap();
    system.entered();
    let _start = clock.next();
    first.stop();
    eventually(|| devices.calls.count("close mic") == 1);
    assert!(devices.sinks.lock().unwrap()[0].cutoff().is_cut());
    second.stop();
    system.release();
}

#[test]
fn after_the_cut_no_frame_reaches_the_listener_whatever_the_line_holds() {
    for held_device in [AudioError::NoOutput, AudioError::NoInput] {
        let (devices, clock) = Devices::new(Holds::default());
        let (sink, heard) = counting_sink();
        let mut microphone = devices.cpal_microphone();
        microphone.start(sink.clone()).unwrap();
        clock.next();
        let delivering = devices.sinks.lock().unwrap()[0].clone();
        delivering.samples(vec![0.0]);
        assert_eq!(heard.load(Ordering::Relaxed), 1);

        let (system, held) = hold();
        let (line, calls) = (Arc::clone(&devices.line), devices.calls.clone());
        let other = std::thread::spawn(move || {
            drop(open_fake(&line, held_device, "other", &calls, Some(held)));
        });
        system.entered();
        // What a Stop does, from its own thread.
        sink.cutoff().cut();
        delivering.samples(vec![0.0]);
        assert_eq!(heard.load(Ordering::Relaxed), 1);
        eventually(|| devices.calls.count("close mic") == 1);
        system.release();
        other.join().unwrap();
    }
}

#[test]
fn a_microphone_stopped_while_the_system_opens_it_is_never_started() {
    let (devices, clock, system) = holding(AudioError::NoInput);
    let mut session = devices.session(&wake());
    session.listen().unwrap();
    system.entered();
    let _start = clock.next();
    session.stop();
    system.release();
    eventually(|| devices.calls.count("close mic") == 1);
    assert_eq!(devices.calls.count("play mic"), 0);
}
