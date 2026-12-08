//! The loop on fake ports (`fakes`): each wait of the Swift controller it mirrors, without a clock or a
//! device.

use super::core::Event;
use super::fakes::*;
use super::*;
use crate::front_end::{FRAME_SAMPLES, SilenceEndOfTurn};
use soyeht_protocol::client_policy::{VOICE_FRAME_MS, VOICE_PRE_ROLL_MS, VOICE_SPEECH_START_MS};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

const REPLY: &str = "Hi there, friend. How can I help you today?";

#[test]
fn a_spoken_turn_reaches_the_agent_and_its_reply_is_spoken_in_order() {
    let mut rig = Rig::started();
    assert_eq!(rig.mic.lock().unwrap().started, 1);
    assert_eq!(rig.phase(), VoiceTurnPhase::Waiting);

    rig.hear(3, 0.9);
    assert_eq!(rig.phase(), VoiceTurnPhase::Hearing);
    rig.hear(8, 0.9);
    rig.recognized(SpeechEvent::Partial("what time".to_owned()));
    assert_eq!(rig.status.lock().unwrap().partial_transcript, "what time");
    rig.hear(11, 0.1);
    assert_eq!(rig.phase(), VoiceTurnPhase::Finalizing);
    assert!(rig.recognizer().lock().unwrap().finished);
    rig.recognized(SpeechEvent::Final("what time is it".to_owned()));
    assert_eq!(
        rig.turns(),
        [VoiceTurn {
            text: "what time is it".to_owned(),
            heard_of_interrupted_reply: None
        }]
    );
    assert_eq!(rig.status.lock().unwrap().state, VoiceTurnState::Thinking);

    rig.replied("Hi there, friend. How can", false, "m1");
    assert_eq!(rig.played(), 1);
    assert_eq!(rig.status.lock().unwrap().state, VoiceTurnState::Speaking);
    assert_eq!(
        rig.status.lock().unwrap().current_sentence.as_deref(),
        Some("Hi there, friend.")
    );
    rig.finish_playback();
    rig.replied(REPLY, true, "m1");
    assert_eq!(rig.played(), 2);
    rig.finish_playback();
    assert_eq!(rig.phase(), VoiceTurnPhase::Waiting);
    assert_eq!(
        *rig.voice.spoken.lock().unwrap(),
        ["Hi there, friend.", "How can I help you today?"]
    );
    assert!(rig.status.lock().unwrap().current_speech.is_none());
}

#[test]
fn the_recognizer_is_given_the_audio_from_before_the_voice_and_then_every_frame() {
    let mut rig = Rig::started();
    let frames_of = |ms: u64| usize::try_from(ms / VOICE_FRAME_MS).unwrap_or(usize::MAX);
    let (silent, noticed) = (6, frames_of(VOICE_SPEECH_START_MS));
    rig.hear(silent, 0.0);
    rig.hear(noticed, 0.9);
    let recognizer = rig.recognizer();
    // The audio starts one pre-roll before the voice began, or at the start of the stream.
    let from = silent.saturating_sub(frames_of(VOICE_PRE_ROLL_MS));
    assert_eq!(
        recognizer.lock().unwrap().fed.len(),
        (silent + noticed - from) * FRAME_SAMPLES
    );
    rig.hear(2, 0.9);
    assert_eq!(
        recognizer.lock().unwrap().fed.len(),
        (silent + noticed + 2 - from) * FRAME_SAMPLES
    );
    rig.hear(11, 0.1);
    let fed = recognizer.lock().unwrap().fed.len();
    assert!(recognizer.lock().unwrap().finished);
    // Nothing is fed once the turn was handed over for its final text.
    rig.hear(2, 0.1);
    assert_eq!(recognizer.lock().unwrap().fed.len(), fed);
}

/// A loop that gives a recognizer 300 ms after the end of a turn for its final text.
fn rig_with_a_short_finalize_wait() -> Rig {
    let turn = VoiceTurnConfig {
        finalize_timeout_ms: 300,
        ..VoiceTurnConfig::default()
    };
    Rig::started_with(turn, Arc::new(SilenceEndOfTurn))
}

#[test]
fn the_last_partial_text_is_used_when_the_recognizer_never_finishes() {
    let mut rig = rig_with_a_short_finalize_wait();
    rig.talk_then_pause("open the file");
    assert_eq!(rig.phase(), VoiceTurnPhase::Finalizing);
    rig.hear(12, 0.1);
    assert_eq!(rig.turns()[0].text, "open the file");
    assert!(rig.recognizer().lock().unwrap().cancelled);
    // The words were not lost, so the person is not told they were.
    assert_eq!(rig.failure(), None);
}

#[test]
fn a_turn_whose_recognizer_gives_nothing_in_time_is_lost_with_a_failure_shown() {
    let mut rig = rig_with_a_short_finalize_wait();
    rig.hear(3, 0.9);
    rig.hear(11, 0.1);
    assert_eq!(rig.phase(), VoiceTurnPhase::Finalizing);
    rig.hear(12, 0.1);
    assert!(rig.turns().is_empty());
    assert_eq!(
        rig.failure().as_deref(),
        Some("The recognizer did not answer in time, so what you said was lost.")
    );
}

/// Speech while the agent thinks: a recognizer listens (a probe), the person pauses, and it is told to finish.
fn a_probe_that_is_finishing(final_wait: Option<i64>) -> Rig {
    let mut rig = Rig::started();
    rig.say("run the tests");
    rig.hear(11, 0.9);
    assert_eq!(rig.phase(), VoiceTurnPhase::ProbingWait);
    rig.recognizer().lock().unwrap().final_wait = final_wait;
    // What it has heard so far is a listener's noise, which does not take the turn.
    rig.recognized(SpeechEvent::Partial("mhm".to_owned()));
    rig.hear(11, 0.1);
    assert!(rig.recognizer().lock().unwrap().finished, "told to finish");
    rig
}

#[test]
fn a_probe_waits_for_a_recognizer_that_asked_for_more_time_and_is_dropped_with_a_failure_when_it_did_not()
 {
    // Past the probe's own limit (1.5 s), 60 frames of 32 ms later, the words still come.
    let mut rig = a_probe_that_is_finishing(Some(5_000));
    rig.hear(60, 0.1);
    assert_eq!(rig.phase(), VoiceTurnPhase::ProbingWait);
    rig.recognized(SpeechEvent::Final("stop that".to_owned()));
    // The late words took the turn, as the words of a probe that is not late do.
    assert_eq!(rig.phase(), VoiceTurnPhase::Hearing);
    assert_eq!(rig.failure(), None);
    // One that asked for nothing is given a turn's own wait (`finalizeTimeoutMs`, 3 s) from the request,
    // and is then dropped, and the person is told.
    let mut rig = a_probe_that_is_finishing(None);
    rig.hear(60, 0.1);
    assert_eq!(rig.phase(), VoiceTurnPhase::ProbingWait);
    rig.hear(40, 0.1);
    assert_eq!(rig.phase(), VoiceTurnPhase::WaitingReply);
    assert_eq!(rig.turns().len(), 1);
    assert!(
        rig.failure()
            .is_some_and(|failure| failure.contains("did not answer in time"))
    );
}

#[test]
fn a_recognizer_that_asks_for_more_time_gets_it_and_one_that_does_not_say_still_times_out() {
    let mut rig = rig_with_a_short_finalize_wait();
    rig.hear(3, 0.9);
    rig.recognizer().lock().unwrap().final_wait = Some(2_000);
    rig.hear(11, 0.1);
    // 12 frames of 32 ms are past the 300 ms of the loop and well inside the 2 s the recognizer asked.
    rig.hear(12, 0.1);
    assert_eq!(rig.phase(), VoiceTurnPhase::Finalizing);
    rig.recognized(SpeechEvent::Final("a long turn".to_owned()));
    assert_eq!(rig.turns()[0].text, "a long turn");
    assert_eq!(rig.failure(), None);
}

#[test]
fn a_recognizer_that_fails_in_a_pause_still_gives_the_turn_its_words() {
    let mut rig = Rig::started();
    rig.talk_then_pause("open the file");
    rig.recognized(SpeechEvent::Failed("the recognizer stopped".to_owned()));
    assert_eq!(rig.turns()[0].text, "open the file");
    assert_eq!(rig.failure().as_deref(), Some("the recognizer stopped"));
}

#[test]
fn a_model_that_fails_to_answer_ends_the_turn_at_the_pause_and_says_so() {
    let model = Arc::new(ScriptedEndOfTurn {
        complete: AtomicBool::new(false),
        fails: AtomicBool::new(true),
    });
    let mut rig = Rig::started_with(VoiceTurnConfig::default(), model);
    rig.talk_then_pause("hello");
    assert_eq!(rig.phase(), VoiceTurnPhase::Finalizing);
    assert!(rig.failure().unwrap().contains("voice model failed"));
}

#[test]
fn a_reply_no_voice_turn_asked_for_is_spoken_and_one_with_nothing_to_say_ends_the_wait() {
    let mut rig = Rig::started();
    rig.replied("Good morning, how are you?", true, "x");
    assert_eq!(rig.played(), 1);
    rig.finish_playback();
    assert_eq!(rig.phase(), VoiceTurnPhase::Waiting);

    rig.say("run the tests");
    assert_eq!(rig.phase(), VoiceTurnPhase::WaitingReply);
    rig.core.handle(Event::ReplyEnded);
    rig.pump();
    assert_eq!(rig.phase(), VoiceTurnPhase::Waiting);
}

#[test]
fn a_second_message_is_a_reply_of_its_own_and_is_spoken_after_the_first() {
    let mut rig = Rig::started();
    rig.two_messages();
    assert_eq!(rig.played(), 1);
    rig.finish_playback();
    assert_eq!(rig.played(), 2);
    rig.finish_playback();
    assert_eq!(
        *rig.voice.spoken.lock().unwrap(),
        [
            "First message here, long enough.",
            "Second message here, long enough."
        ]
    );
}

/// What a reply that comes while the person talks does, however the person began to talk: it is held,
/// with the audio it has, made once, and spoken when the floor is free.
#[test]
fn a_reply_that_comes_while_the_person_talks_is_held_made_once_and_spoken_when_they_stop() {
    // Talking over the wait for the reply (the voice answers at once or late), or talking with no
    // turn pending.
    for (pending_turn, slow_voice) in [(true, false), (true, true), (false, false)] {
        let mut rig = Rig::started();
        if pending_turn {
            rig.say("run the tests");
        }
        rig.workers.deferred.store(slow_voice, Ordering::Relaxed);
        if pending_turn {
            // The slow voice is still making the sentence when the person begins to talk; the
            // other has not been asked for it yet.
            if slow_voice {
                rig.replied("Good morning, how are you?", true, "m1");
            }
            rig.hear(11, 0.9);
            assert_eq!(rig.phase(), VoiceTurnPhase::ProbingWait);
            if !slow_voice {
                rig.replied("Good morning, how are you?", true, "m1");
            }
        } else {
            rig.hear(3, 0.9);
            rig.replied("Good morning, how are you?", true, "m1");
        }
        // The voice that was slow finishes now, and the sentence is still held.
        let queued: Vec<_> = rig.workers.queued.lock().unwrap().drain(..).collect();
        for work in queued {
            work();
        }
        rig.pump();
        assert_eq!(rig.played(), 0);
        if pending_turn {
            // The person is only humming along: the probe ends and the avatar speaks.
            rig.recognized(SpeechEvent::Partial("mhm".to_owned()));
            rig.hear(11, 0.1);
            rig.recognized(SpeechEvent::Final("mhm".to_owned()));
        } else {
            rig.core.handle(Event::Interrupt);
            rig.pump();
        }
        assert_eq!(rig.played(), 1);
        assert_eq!(rig.voice.spoken.lock().unwrap().len(), 1);
    }
}

#[test]
fn a_sentence_that_cannot_be_made_is_reported_and_the_next_one_is_spoken() {
    let mut rig = Rig::new();
    *rig.voice.fail_on.lock().unwrap() = Some("First sentence is fine, it is long.".to_owned());
    rig.start().unwrap();
    rig.replied(
        "First sentence is fine, it is long. Second sentence follows right after that.",
        true,
        "m",
    );
    assert_eq!(rig.played(), 1);
    assert_eq!(rig.failure().as_deref(), Some("scripted"));
}

#[test]
fn a_voice_that_cannot_start_a_thread_ends_the_sentence_with_a_failure_and_does_not_hang() {
    let mut rig = Rig::new();
    rig.workers.refuse.store(true, Ordering::Relaxed);
    rig.start().unwrap();
    rig.replied("Good morning, how are you?", true, "m");
    assert_eq!(rig.played(), 0);
    assert_eq!(rig.failure().as_deref(), Some("The voice could not start."));
    assert_eq!(rig.phase(), VoiceTurnPhase::Waiting);
}

#[test]
fn talking_over_the_reply_stops_it_and_says_what_was_heard() {
    let mut rig = Rig::started();
    rig.say("tell me a story");
    rig.replied(REPLY, false, "m1");
    assert_eq!(rig.played(), 1);
    // Half of the first sentence has been heard.
    rig.speaker.lock().unwrap().position = 0.5;

    rig.hear(11, 0.9);
    assert_eq!(rig.phase(), VoiceTurnPhase::Probing);
    rig.recognized(SpeechEvent::Partial("wait stop".to_owned()));
    assert_eq!(rig.speaker.lock().unwrap().stopped, 1);
    assert_eq!(rig.cancelled.load(Ordering::Relaxed), 1);
    assert_eq!(rig.phase(), VoiceTurnPhase::Hearing);
    assert_eq!(rig.status.lock().unwrap().partial_transcript, "wait stop");

    rig.hear(11, 0.1);
    assert_eq!(rig.phase(), VoiceTurnPhase::Finalizing);
    rig.recognized(SpeechEvent::Final("wait stop that".to_owned()));
    assert_eq!(
        rig.turns().last().unwrap(),
        &VoiceTurn {
            text: "wait stop that".to_owned(),
            heard_of_interrupted_reply: Some("Hi".to_owned())
        }
    );
    // The late words of the cancelled reply are not spoken as the next one, and do not end the wait
    // for the agent's answer to the new turn.
    rig.replied(REPLY, true, "m1");
    assert_eq!(rig.played(), 1);
    assert_eq!(rig.phase(), VoiceTurnPhase::WaitingReply);
    rig.replied("Of course, here it is.", true, "m2");
    assert_eq!(rig.played(), 2);
}

#[test]
fn the_avatars_own_voice_is_not_an_interruption_and_is_not_shown() {
    let mut rig = Rig::started();
    rig.say("hello");
    rig.replied("Hi there, friend. How", false, "m1");
    rig.hear(11, 0.9);
    rig.recognized(SpeechEvent::Partial("hi there friend".to_owned()));
    assert_eq!(rig.speaker.lock().unwrap().stopped, 0);
    assert_eq!(rig.status.lock().unwrap().partial_transcript, "hello");
    rig.hear(11, 0.1);
    rig.recognized(SpeechEvent::Final("hi there friend".to_owned()));
    assert_eq!(rig.phase(), VoiceTurnPhase::Playing);
}

#[test]
fn half_duplex_does_not_hear_the_person_while_the_avatar_speaks_and_a_key_stops_it() {
    let turn = VoiceTurnConfig {
        half_duplex: true,
        ..VoiceTurnConfig::default()
    };
    let mut rig = Rig::started_with(turn, Arc::new(SilenceEndOfTurn));
    rig.say("tell me a story");
    rig.replied(REPLY, false, "m1");
    assert_eq!(rig.phase(), VoiceTurnPhase::Playing);
    rig.hear(30, 0.9);
    assert_eq!(rig.phase(), VoiceTurnPhase::Playing);
    assert_eq!(rig.recognizers.lock().unwrap().made.len(), 1);
    assert_eq!(rig.speaker.lock().unwrap().stopped, 0);

    rig.core.handle(Event::Interrupt);
    rig.pump();
    assert_eq!(rig.speaker.lock().unwrap().stopped, 1);
    assert_eq!(rig.cancelled.load(Ordering::Relaxed), 1);
    assert_eq!(rig.phase(), VoiceTurnPhase::Waiting);
    // The loudspeaker's tail is not the person's voice.
    rig.hear(5, 0.9);
    assert_eq!(rig.phase(), VoiceTurnPhase::Waiting);
    rig.hear(12, 0.9);
    assert_eq!(rig.phase(), VoiceTurnPhase::Hearing);
}

#[test]
fn the_loop_does_not_start_without_permission_and_keeps_the_microphone_closed() {
    let mut rig = Rig::new();
    rig.recognizers.lock().unwrap().refuse = Some(Authorization::Denied("No.".to_owned()));
    assert_eq!(
        rig.start(),
        Err(VoiceLoopError::NotAuthorized("No.".to_owned()))
    );
    assert_eq!(rig.mic.lock().unwrap().started, 0);
    assert_eq!(rig.phase(), VoiceTurnPhase::Off);
}

#[test]
fn a_microphone_that_cannot_start_leaves_the_loop_off() {
    let mut rig = Rig::new();
    rig.mic.lock().unwrap().fail_to_start = true;
    assert_eq!(rig.start(), Err(VoiceLoopError::Audio(AudioError::NoInput)));
    assert_eq!(rig.phase(), VoiceTurnPhase::Off);
}

#[test]
fn a_second_start_of_a_loop_that_runs_opens_the_microphone_once() {
    let mut rig = Rig::started();
    rig.start().unwrap();
    assert_eq!(rig.mic.lock().unwrap().started, 1);
}

#[test]
fn the_loop_ends_with_the_reason_when_the_audio_stops_under_it_and_the_agents_work_goes_on() {
    let mut rig = Rig::started();
    rig.say("hello");
    let sink = rig.mic.lock().unwrap().sink.clone().unwrap();
    sink.failed(AudioError::Stream);
    rig.pump();
    assert_eq!(rig.phase(), VoiceTurnPhase::Off);
    assert_eq!(rig.failure().as_deref(), Some("The audio device stopped."));
    assert_eq!(rig.mic.lock().unwrap().stopped, 1);
    assert_eq!(rig.cancelled.load(Ordering::Relaxed), 0);
}

fn deliver(rig: &mut Rig) {
    // What the microphone's own thread does: stamp where the buffer arrives.
    let sink = rig.mic.lock().unwrap().sink.clone().unwrap();
    sink.samples(vec![0.0; 16]);
}

/// The clock moves one beat of the watch at a time, as the loop's thread wakes it.
fn advance(rig: &mut Rig, to_ms: i64) {
    let mut now = rig.clock.0.load(Ordering::Relaxed);
    while now < to_ms {
        now = (now + 1_000).min(to_ms);
        rig.clock.0.store(now, Ordering::Relaxed);
        rig.core.tick();
    }
}

#[test]
fn a_microphone_that_delivers_nothing_ends_the_loop_after_the_watchdog() {
    let mut rig = Rig::started();
    deliver(&mut rig);
    rig.pump();
    // Within the limit the loop stays.
    advance(&mut rig, 3_000);
    assert_eq!(rig.phase(), VoiceTurnPhase::Waiting);
    advance(&mut rig, 4_000);
    assert_eq!(rig.phase(), VoiceTurnPhase::Off);
    assert_eq!(
        rig.failure().as_deref(),
        Some("The microphone stopped delivering audio.")
    );
}

/// A wake that is two beats late or more is the process that did not run, not the microphone's
/// silence: the limit counts from the wake, in full.
#[test]
fn a_late_wake_starts_the_count_again_whether_or_not_a_buffer_ever_came() {
    // A pause just over the limit, and an hour; a buffer that came before, and none at all.
    for (wake, delivered) in [(4_600, true), (3_600_000, true), (3_600_000, false)] {
        let mut rig = Rig::build(
            VoiceTurnConfig::default(),
            Arc::new(SilenceEndOfTurn),
            10_000,
        );
        rig.start().unwrap();
        if delivered {
            rig.clock.0.store(1_000, Ordering::Relaxed);
            deliver(&mut rig);
        }
        rig.clock.0.store(wake, Ordering::Relaxed);
        rig.core.tick();
        assert_eq!(rig.phase(), VoiceTurnPhase::Waiting, "{wake} {delivered}");
        // The microphone has its whole limit from the wake: 3 s after a buffer, 10 s for a first.
        let limit = if delivered { 3_000 } else { 10_000 };
        advance(&mut rig, wake + limit);
        assert_eq!(rig.phase(), VoiceTurnPhase::Waiting, "{wake} {delivered}");
        advance(&mut rig, wake + limit + 1_000);
        assert_eq!(rig.phase(), VoiceTurnPhase::Off, "{wake} {delivered}");
    }
}

#[test]
fn a_microphone_that_never_delivers_anything_ends_the_loop_at_the_start_deadline() {
    let mut rig = Rig::build(
        VoiceTurnConfig::default(),
        Arc::new(SilenceEndOfTurn),
        10_000,
    );
    rig.start().unwrap();
    // The first buffer has a longer limit than a running stream.
    advance(&mut rig, 9_000);
    assert_eq!(rig.phase(), VoiceTurnPhase::Waiting);
    advance(&mut rig, 11_000);
    assert_eq!(rig.phase(), VoiceTurnPhase::Off);
    assert_eq!(
        rig.failure().as_deref(),
        Some("The microphone did not deliver any audio.")
    );
}

#[test]
fn stopping_ends_the_microphone_and_what_is_under_way_and_does_not_cancel_the_agent() {
    let mut rig = Rig::started();
    rig.say("hello");
    rig.replied("Hi there, friend. How", false, "m1");
    assert_eq!(rig.played(), 1);
    rig.core.handle(Event::Stop);
    rig.pump();
    assert_eq!(rig.phase(), VoiceTurnPhase::Off);
    assert_eq!(rig.mic.lock().unwrap().stopped, 1);
    assert!(rig.speaker.lock().unwrap().stopped >= 1);
    assert_eq!(rig.cancelled.load(Ordering::Relaxed), 0);
    // A message that arrives after a stop is nobody's.
    rig.replied("More, and more words here.", true, "m1");
    assert_eq!(rig.played(), 1);
}

#[test]
fn the_output_level_follows_the_audio_at_the_speakers_position() {
    let mut rig = Rig::started();
    rig.replied("Good morning, how are you?", true, "x");
    rig.speaker.lock().unwrap().position = 0.25;
    rig.core.tick();
    let status = rig.status.lock().unwrap().clone();
    assert!((status.output_level - 0.1).abs() < 1e-6);
    assert_eq!(status.playback_position, 0.25);
    rig.finish_playback();
    assert_eq!(rig.status.lock().unwrap().output_level, 0.0);
}

/// Waits, on the real clock, until `condition` holds: the loop's thread answers when it can.
fn eventually(condition: impl Fn() -> bool) {
    for _ in 0..2_000 {
        if condition() {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(condition());
}

#[test]
fn the_loop_on_its_own_thread_takes_a_turn_and_speaks_the_reply_and_stops_when_dropped() {
    let (turns, arrived) = mpsc::channel();
    let (mic, speaker): (Arc<Mutex<MicState>>, Arc<Mutex<SpeakerState>>) =
        (Arc::default(), Arc::default());
    let recognizers: Arc<Mutex<Recognizers>> = Arc::default();
    let level = Arc::new(AtomicU32::new(0));
    let changes = Arc::new(AtomicUsize::new(0));
    let counted = changes.clone();
    let (ported_mic, ported_speaker) = (mic.clone(), speaker.clone());
    let (ported_recognizers, ported_level) = (recognizers.clone(), level.clone());
    let handle = VoiceLoop::spawn(
        move || {
            Ok(VoicePorts {
                microphone: Box::new(FakeMic(ported_mic)),
                speaker: Box::new(FakeSpeaker(ported_speaker)),
                recognizing: Box::new(FakeRecognizing(ported_recognizers)),
                synthesizer: Arc::new(FakeVoice::default()),
                activity: Box::new(ScriptedActivity(ported_level)),
                end_of_turn: Arc::new(SilenceEndOfTurn),
            })
        },
        VoiceLoopOptions::half_duplex(),
        VoiceHooks {
            on_turn: Box::new(move |turn| drop(turns.send(turn))),
            on_cancel_reply: Box::new(|| {}),
            on_change: Box::new(move || {
                counted.fetch_add(1, Ordering::Relaxed);
            }),
        },
    )
    .unwrap();
    // `start` returns at once; the loop listens when its thread has opened the microphone.
    handle.start();
    eventually(|| mic.lock().unwrap().sink.is_some());
    let sink = mic.lock().unwrap().sink.clone().unwrap();
    level.store(900, Ordering::Relaxed);
    sink.samples(vec![0.0; 4 * FRAME_SAMPLES]);
    eventually(|| !recognizers.lock().unwrap().made.is_empty());
    let events = recognizers.lock().unwrap().made[0].1.clone();
    events.send(SpeechEvent::Partial("hello".to_owned()));
    level.store(100, Ordering::Relaxed);
    sink.samples(vec![0.0; 12 * FRAME_SAMPLES]);
    eventually(|| {
        recognizers.lock().unwrap().made[0]
            .0
            .lock()
            .unwrap()
            .finished
    });
    events.send(SpeechEvent::Final("hello".to_owned()));
    assert_eq!(
        arrived.recv_timeout(Duration::from_secs(10)).unwrap().text,
        "hello"
    );
    handle.reply_updated("Good morning, how are you?", true, "m1");
    eventually(|| !speaker.lock().unwrap().played.is_empty());
    assert!(changes.load(Ordering::Relaxed) > 0);
    // Dropping the loop returns at once, and the loop's thread closes the microphone.
    drop(handle);
    eventually(|| mic.lock().unwrap().stopped >= 1);
}

#[test]
fn a_loop_that_only_speaks_needs_no_permission_and_no_microphone_and_speaks_what_the_agent_says() {
    let mut rig = Rig::new();
    rig.recognizers.lock().unwrap().refuse = Some(Authorization::Denied("No.".to_owned()));
    rig.start_as(false).unwrap();
    assert_eq!(rig.mic.lock().unwrap().started, 0);
    assert_eq!(rig.phase(), VoiceTurnPhase::Waiting);
    rig.replied("Good morning, how are you?", true, "m1");
    assert_eq!(rig.played(), 1);
    // A key stops the avatar, and what it was saying is not said again.
    rig.core.handle(Event::Interrupt);
    rig.pump();
    assert!(rig.speaker.lock().unwrap().stopped >= 1);
    assert_eq!(rig.cancelled.load(Ordering::Relaxed), 1);
    assert_eq!(rig.phase(), VoiceTurnPhase::Waiting);
    // No microphone delivers anything, and the watch does not end a loop that has none.
    advance(&mut rig, 60_000);
    assert_eq!(rig.phase(), VoiceTurnPhase::Waiting);
    assert_eq!(rig.recognizers.lock().unwrap().made.len(), 0);
}

#[test]
fn a_turn_the_agent_refused_ends_the_wait_and_says_why() {
    let mut rig = Rig::started();
    rig.say("run the tests");
    assert_eq!(rig.phase(), VoiceTurnPhase::WaitingReply);
    rig.core
        .handle(Event::TurnRefused("The agent is busy.".to_owned()));
    rig.pump();
    assert_eq!(rig.phase(), VoiceTurnPhase::Waiting);
    assert_eq!(rig.failure().as_deref(), Some("The agent is busy."));
}

#[test]
fn the_pane_is_told_only_when_what_the_stage_reads_changed() {
    let mut rig = Rig::started();
    let before = rig.changes.load(Ordering::Relaxed);
    assert!(before > 0);
    // Frames of silence change nothing the stage draws: no wake for each of them.
    rig.hear(5, 0.0);
    assert_eq!(rig.changes.load(Ordering::Relaxed), before);
    // The person begins to talk: one event, one redraw.
    rig.hear(3, 0.9);
    assert_eq!(rig.changes.load(Ordering::Relaxed), before + 1);
    let after = rig.changes.load(Ordering::Relaxed);
    rig.core.handle(Event::ReplyEnded);
    assert_eq!(rig.changes.load(Ordering::Relaxed), after);
}

#[test]
fn a_speaker_that_fails_is_closed_and_the_next_sentence_plays() {
    let mut rig = Rig::started();
    rig.two_messages();
    assert_eq!(rig.played(), 1);
    let stopped = rig.speaker.lock().unwrap().stopped;
    let done = rig.speaker.lock().unwrap().done.remove(0);
    done.finish(Err(AudioError::Stream));
    rig.pump();
    // The dead stream is closed, so the loudspeaker opens a new one, and the loop goes on.
    assert_eq!(rig.speaker.lock().unwrap().stopped, stopped + 1);
    assert_eq!(rig.played(), 2);
    assert_eq!(rig.failure().as_deref(), Some("The audio device stopped."));
    rig.finish_playback();
    assert_eq!(rig.phase(), VoiceTurnPhase::Waiting);
}

#[test]
fn a_stop_that_came_while_the_permission_was_asked_keeps_the_microphone_closed() {
    let mut rig = Rig::new();
    // The start was asked for, then the loop was stopped from outside while the permission waited.
    let asked_at = rig.mailbox.stops();
    rig.mailbox.note_stop();
    assert!(rig.core.begin(true, asked_at).is_ok());
    rig.pump();
    assert_eq!(rig.mic.lock().unwrap().started, 0);
    assert_eq!(rig.phase(), VoiceTurnPhase::Off);
}

#[test]
fn what_a_microphone_that_was_stopped_says_late_is_not_heard() {
    let mut rig = Rig::started();
    let old = rig.mic.lock().unwrap().sink.clone().unwrap();
    rig.core.handle(Event::Stop);
    rig.start().unwrap();
    // The first microphone's thread delivers loud audio, and then says it failed.
    rig.level.store(900, Ordering::Relaxed);
    old.samples(vec![0.0; 4 * FRAME_SAMPLES]);
    old.failed(AudioError::Stream);
    rig.pump();
    assert_eq!(rig.phase(), VoiceTurnPhase::Waiting);
    assert!(rig.failure().is_none());
    // It did not feed the watch either: the new microphone's silence is judged on its own.
    // A stamp of the first microphone would end the loop once it is older than the limit (3 s).
    advance(&mut rig, 4_000);
    assert_eq!(rig.phase(), VoiceTurnPhase::Waiting);
}

#[test]
fn the_stage_sees_a_level_only_when_it_moves_by_a_step() {
    let shown = LoopStatus::default();
    let mut status = shown.clone();
    status.input_level = LEVEL_STEP / 2.0;
    status.output_level = LEVEL_STEP / 2.0;
    assert!(!status.differs_on_stage(&shown));
    status.input_level = LEVEL_STEP * 2.0;
    assert!(status.differs_on_stage(&shown));
}

#[test]
fn only_the_microphone_is_dropped_when_the_mailbox_is_full() {
    let (mailbox, events) = Mailbox::new();
    let buffer = || Event::Samples {
        generation: 1,
        samples: vec![0.0; 4],
    };
    for _ in 0..MAILBOX_AUDIO_BUFFERS + 100 {
        mailbox.post(buffer());
    }
    mailbox.post(Event::Stop);
    mailbox.post(Event::ReplyEnded);
    let mut audio = 0;
    let mut control = Vec::new();
    while let Ok(event) = events.try_recv() {
        match event {
            Event::Samples { .. } => audio += 1,
            Event::Stop => control.push("stop"),
            Event::ReplyEnded => control.push("reply ended"),
            _ => {}
        }
    }
    assert_eq!(audio, MAILBOX_AUDIO_BUFFERS);
    assert_eq!(control, ["stop", "reply ended"]);
    // Buffers that the loop took leave room for the next.
    mailbox.audio_taken();
    mailbox.post(buffer());
    assert!(matches!(events.try_recv(), Ok(Event::Samples { .. })));
}

/// The loop, what its fake microphone and recognizers saw, and the way to let it go on.
type HeldLoop = (
    VoiceLoop,
    Arc<Mutex<MicState>>,
    Arc<Mutex<Recognizers>>,
    mpsc::Sender<()>,
);

/// A loop whose thread is held in its first redraw while the microphone fills the mailbox, as a
/// voice or a device that blocks it would hold it; `release` lets it go on.
fn loop_held_behind_a_full_mailbox() -> HeldLoop {
    let (release, held) = mpsc::channel::<()>();
    let mic: Arc<Mutex<MicState>> = Arc::default();
    let ported = mic.clone();
    let recognizers: Arc<Mutex<Recognizers>> = Arc::default();
    let (ported_recognizers, level) = (recognizers.clone(), Arc::new(AtomicU32::new(900)));
    let first = AtomicBool::new(true);
    let handle = VoiceLoop::spawn(
        move || {
            Ok(VoicePorts {
                microphone: Box::new(FakeMic(ported)),
                speaker: Box::new(FakeSpeaker(Arc::default())),
                recognizing: Box::new(FakeRecognizing(ported_recognizers)),
                synthesizer: Arc::new(FakeVoice::default()),
                activity: Box::new(ScriptedActivity(level)),
                end_of_turn: Arc::new(SilenceEndOfTurn),
            })
        },
        VoiceLoopOptions::half_duplex(),
        VoiceHooks {
            on_turn: Box::new(|_| {}),
            on_cancel_reply: Box::new(|| {}),
            on_change: Box::new(move || {
                if first.swap(false, Ordering::Relaxed) {
                    held.recv().ok();
                }
            }),
        },
    )
    .unwrap();
    handle.start();
    eventually(|| mic.lock().unwrap().sink.is_some());
    let sink = mic.lock().unwrap().sink.clone().unwrap();
    for _ in 0..MAILBOX_AUDIO_BUFFERS + 500 {
        sink.samples(vec![0.0; FRAME_SAMPLES]);
    }
    (handle, mic, recognizers, release)
}

#[test]
fn a_stop_and_a_drop_reach_a_loop_that_is_far_behind_and_the_audio_behind_them_is_not_heard() {
    // The buffers that wait are loud: heard, they would begin a turn and start a recognizer.
    let (handle, mic, recognizers, release) = loop_held_behind_a_full_mailbox();
    handle.stop();
    release.send(()).unwrap();
    eventually(|| mic.lock().unwrap().stopped >= 1);
    assert_eq!(handle.status().phase, VoiceTurnPhase::Off);
    assert!(recognizers.lock().unwrap().made.is_empty());
    let (handle, mic, recognizers, release) = loop_held_behind_a_full_mailbox();
    drop(handle);
    release.send(()).unwrap();
    eventually(|| mic.lock().unwrap().stopped >= 1);
    assert!(recognizers.lock().unwrap().made.is_empty());
}

#[test]
fn a_loop_that_is_behind_reads_the_latest_of_each_message_and_a_device_says_it_failed_once() {
    let rig = Rig::started();
    // The pane's updates pile up while the loop's thread is elsewhere: one event, the latest of each.
    for words in ["Good", "Good morning,", "Good morning, how are you?"] {
        rig.mailbox.reply(words, false, "m1");
    }
    rig.mailbox
        .reply("Another message that is long enough.", true, "m2");
    rig.mailbox.reply("Good morning, how are you?", true, "m1");
    assert_eq!(
        std::iter::from_fn(|| rig.events.try_recv().ok())
            .filter(|event| matches!(event, Event::Replies))
            .count(),
        1
    );
    let latest = rig.mailbox.take_replies();
    assert_eq!(
        latest
            .iter()
            .map(|reply| (reply.id.as_str(), reply.markdown.as_str(), reply.is_final))
            .collect::<Vec<_>>(),
        [
            ("m1", "Good morning, how are you?", true),
            ("m2", "Another message that is long enough.", true)
        ]
    );
    // A stream that ends calls its error callback again and again.
    let sink = rig.mic.lock().unwrap().sink.clone().unwrap();
    for _ in 0..5 {
        sink.failed(AudioError::Stream);
    }
    assert_eq!(
        std::iter::from_fn(|| rig.events.try_recv().ok())
            .filter(|event| matches!(event, Event::AudioFailed { .. }))
            .count(),
        1
    );
}

#[test]
fn ports_that_cannot_be_built_are_the_failure_and_the_loop_stays_off() {
    let (reasons, told) = mpsc::channel();
    let handle = VoiceLoop::spawn(
        || Err("Install the voice model first.".to_owned()),
        VoiceLoopOptions::half_duplex(),
        VoiceHooks {
            on_turn: Box::new(|_| {}),
            on_cancel_reply: Box::new(|| {}),
            on_change: Box::new(move || {
                reasons.send(()).ok();
            }),
        },
    )
    .unwrap();
    told.recv_timeout(Duration::from_secs(10)).unwrap();
    let status = handle.status();
    assert_eq!(status.phase, VoiceTurnPhase::Off);
    assert_eq!(
        status.failure.as_deref(),
        Some("Install the voice model first.")
    );
    // What the pane says to a loop that has ended is dropped, not waited for.
    handle.start();
    handle.reply_updated("Good morning, how are you?", true, "m1");
    handle.stop();
}

#[test]
fn a_talk_over_the_wait_that_goes_past_the_limit_is_read_at_the_limit_and_its_words_take_the_turn()
{
    // A recognizer that reads the whole talk at its end (Whisper, a cloud provider) says nothing
    // before: the talk is finished at the limit and not dropped unread.
    let mut rig = Rig::started();
    rig.say("run the tests");
    assert_eq!(rig.phase(), VoiceTurnPhase::WaitingReply);
    let frames = usize::try_from(2_200 / VOICE_FRAME_MS).unwrap_or(0);
    rig.hear(frames, 0.9);
    let probe = rig.recognizer();
    assert!(probe.lock().unwrap().finished);
    assert!(!probe.lock().unwrap().cancelled);
    assert_eq!(rig.phase(), VoiceTurnPhase::ProbingWait);
    rig.recognized(SpeechEvent::Final("stop and do this instead".to_owned()));
    assert_eq!(rig.phase(), VoiceTurnPhase::Hearing);
    assert_eq!(rig.cancelled.load(Ordering::Relaxed), 1);
}
