//! Regression tests for voice loop playback epochs, awaiting-answer speech, speaker errors, and
//! slow output device opens.

use super::core::Event;
use super::fakes::Rig;
use super::tests::advance;
use super::*;
use soyeht_protocol::client_policy::{VOICE_FRAME_MS, VOICE_START_DEADLINE_MS};
use std::sync::atomic::Ordering;

#[test]
fn a_stale_playback_end_after_a_deadline_timeout_leaves_the_next_sentence_playing() {
    let deadline = VOICE_START_DEADLINE_MS as i64;
    let mut rig = Rig::started();
    rig.replied(
        "First sentence is long enough. Second sentence is long enough.",
        true,
        "m1",
    );
    assert_eq!(rig.played(), 1);
    assert_eq!(rig.voice.spoken.lock().unwrap().len(), 2);
    // Keep sentence 1's PlaybackDone to fire late, after the deadline ends sentence 1.
    let stale_done = rig.speaker.lock().unwrap().done.remove(0);
    advance(&mut rig, 1_000 + deadline + 1_000);
    // Sentence 2 started from the already-prepared prefetch without synthesizing it again.
    assert_eq!(rig.played(), 2);
    assert_eq!(rig.voice.spoken.lock().unwrap().len(), 2);
    assert_eq!(rig.phase(), VoiceTurnPhase::Playing);
    let stopped_before = rig.speaker.lock().unwrap().stopped;
    // The stale PlaybackEnded from sentence 1 changes nothing.
    stale_done.finish(Ok(()));
    rig.pump();
    assert_eq!(rig.phase(), VoiceTurnPhase::Playing);
    assert_eq!(rig.speaker.lock().unwrap().stopped, stopped_before);
    assert_eq!(
        rig.status.lock().unwrap().current_sentence.as_deref(),
        Some("Second sentence is long enough.")
    );
    // Sentence 2's own end finishes the reply.
    rig.finish_playback();
    assert_eq!(rig.phase(), VoiceTurnPhase::Waiting);
}

#[test]
fn speaking_while_a_permission_waited_and_was_answered_before_recognition_ends_never_cancels() {
    let mut rig = Rig::started();
    rig.say("run the build");
    assert_eq!(rig.phase(), VoiceTurnPhase::WaitingReply);
    // Reply m1 begins streaming (registered in ReplyFeed) before the agent waits for permission.
    rig.replied("Starting", false, "m1");
    assert_eq!(rig.phase(), VoiceTurnPhase::WaitingReply);
    rig.core.handle(Event::AwaitingAnswer(true));
    // Person speaks while the permission waits; recognizer starts probing and finishes on pause.
    let barge_frames = usize::try_from(400 / VOICE_FRAME_MS).unwrap_or(15);
    rig.hear(barge_frames, 0.9);
    assert_eq!(rig.phase(), VoiceTurnPhase::ProbingWait);
    rig.hear(11, 0.1);
    assert!(rig.recognizer().lock().unwrap().finished);
    // Person clicks Allow while the recognizer is still decoding.
    rig.core.handle(Event::AwaitingAnswer(false));
    rig.recognized(SpeechEvent::Final("also run the tests".to_owned()));
    // Finish the turn so it submits as a normal message.
    rig.hear(11, 0.1);
    assert_eq!(rig.cancelled.load(Ordering::Relaxed), 0);
    assert_eq!(
        rig.turns().last(),
        Some(&VoiceTurn {
            text: "also run the tests".to_owned(),
            heard_of_interrupted_reply: None,
        })
    );
    // Reply m1 was not dropped inside the loop: its sentences still play when they arrive.
    rig.replied("Starting the build. All green now.", true, "m1");
    assert_eq!(rig.played(), 1);
    rig.finish_playback();
    assert_eq!(rig.played(), 2);
}

#[test]
fn a_recovered_loudspeaker_does_not_clear_an_unrelated_error_shown_since() {
    let mut rig = Rig::started();
    rig.speaker.lock().unwrap().fail_to_play = Some(AudioError::NoOutput);
    rig.replied("First reply cannot play.", true, "m1");
    assert_eq!(rig.failure().as_deref(), Some("There is no loudspeaker."));
    // Speaker recovers, then a synthesis error happens before the next sentence plays.
    rig.speaker.lock().unwrap().fail_to_play = None;
    *rig.voice.fail_on.lock().unwrap() = Some("Broken sentence here.".to_owned());
    rig.replied(
        "Broken sentence here. Next sentence plays fine.",
        true,
        "m2",
    );
    assert_eq!(rig.phase(), VoiceTurnPhase::Playing);
    assert_eq!(rig.failure().as_deref(), Some("scripted"));
}

#[test]
fn a_stream_error_clears_when_a_later_sentence_plays() {
    let mut rig = Rig::new();
    rig.start_as(false).unwrap();
    rig.replied("First sentence stops mid-stream.", true, "m1");
    assert_eq!(rig.phase(), VoiceTurnPhase::Playing);
    let done = rig.speaker.lock().unwrap().done.remove(0);
    done.finish(Err(AudioError::Stream));
    rig.pump();
    assert_eq!(rig.phase(), VoiceTurnPhase::Waiting);
    assert_eq!(rig.failure().as_deref(), Some("The audio device stopped."));
    // A later sentence plays cleanly on the new device and clears the speaker error.
    rig.replied("Second reply plays cleanly.", true, "m2");
    assert_eq!(rig.phase(), VoiceTurnPhase::Playing);
    assert_eq!(rig.failure(), None);
}

#[test]
fn a_slow_speaker_open_does_not_eat_the_sentence_playback_deadline() {
    let deadline = VOICE_START_DEADLINE_MS as i64;
    let mut rig = Rig::started();
    // Opening the device blocks for less than 2 * beat (so tick does not treat it as a sleep).
    let open_delay = 1_500;
    rig.speaker.lock().unwrap().play_delay_ms = open_delay;
    rig.voice.sample_count.store(2 * 16_000, Ordering::Relaxed);
    rig.replied("A two second sentence on a slow device.", true, "m1");
    assert_eq!(rig.clock.0.load(Ordering::Relaxed), open_delay);
    assert_eq!(rig.phase(), VoiceTurnPhase::Playing);
    // Matches `run()` calling `tick_if_due()` right after handling the event (< 2 * beat, not late).
    rig.core.tick();
    // Past (0 + 2_000 + deadline), the sentence is still within (open_delay + 2_000 + deadline).
    advance(&mut rig, open_delay + 2_000 + deadline);
    assert_eq!(rig.phase(), VoiceTurnPhase::Playing);
    // Once past (open_delay + 2_000 + deadline), the deadline fires.
    advance(&mut rig, open_delay + 2_000 + deadline + 1_000);
    assert_eq!(rig.phase(), VoiceTurnPhase::Waiting);
    assert_eq!(rig.failure().as_deref(), Some("The audio device stopped."));
}

#[test]
fn two_synthesis_failures_drop_the_reply_and_the_next_reply_recovers() {
    let mut rig = Rig::started();
    rig.say("hello");
    rig.voice.fail_all.store(true, Ordering::Relaxed);
    rig.replied(
        "First sentence fails here. Second sentence fails here. Third never tried.",
        false,
        "m1",
    );
    assert_eq!(
        *rig.voice.spoken.lock().unwrap(),
        ["First sentence fails here.", "Second sentence fails here."]
    );
    assert_eq!(rig.phase(), VoiceTurnPhase::Waiting);
    assert_eq!(rig.failure().as_deref(), Some("scripted"));
    assert_eq!(rig.cancelled.load(Ordering::Relaxed), 0);
    // Late growth of the same dropped message is ignored.
    rig.replied(
        "First sentence fails here. Second sentence fails here. Third never tried. Fourth late.",
        true,
        "m1",
    );
    assert_eq!(rig.voice.spoken.lock().unwrap().len(), 2);
    // The next reply is tried again from zero.
    rig.voice.fail_all.store(false, Ordering::Relaxed);
    rig.replied("Next reply works fine.", true, "m2");
    assert_eq!(rig.played(), 1);
    assert_eq!(rig.phase(), VoiceTurnPhase::Playing);
}

#[test]
fn one_synthesis_failure_or_unpronounceable_sentence_keeps_speaking() {
    let mut rig = Rig::started();
    *rig.voice.silent_on.lock().unwrap() = Some("Silent one here.".to_owned());
    rig.replied("Silent one here.", true, "m0");
    assert_eq!(rig.played(), 0);
    assert_eq!(rig.failure(), None);
    *rig.voice.fail_on.lock().unwrap() = Some("Middle fails here.".to_owned());
    rig.replied(
        "First plays fine. Middle fails here. Silent one here. Last plays fine.",
        true,
        "m1",
    );
    assert_eq!(rig.played(), 1);
    rig.finish_playback();
    assert_eq!(rig.played(), 2);
    assert_eq!(rig.failure().as_deref(), Some("scripted"));
    rig.finish_playback();
    assert_eq!(rig.phase(), VoiceTurnPhase::Waiting);
}

#[test]
fn a_recognizer_failure_while_speaking_replaces_once_and_keeps_the_error() {
    let mut rig = Rig::started();
    rig.hear(3, 0.9);
    rig.recognized(SpeechEvent::Partial("hello".to_owned()));
    rig.hear(2, 0.9);
    rig.recognized(SpeechEvent::Failed("offline".to_owned()));
    assert_eq!(rig.failure().as_deref(), Some("offline"));
    assert_eq!(rig.recognizers.lock().unwrap().made.len(), 2);
    assert_eq!(rig.status.lock().unwrap().partial_transcript, "hello");
    rig.hear(2, 0.9);
    rig.recognized(SpeechEvent::Partial("world".to_owned()));
    assert_eq!(rig.status.lock().unwrap().partial_transcript, "hello world");
    assert_eq!(rig.failure().as_deref(), Some("offline"));
    rig.recognized(SpeechEvent::Failed("still offline".to_owned()));
    assert_eq!(rig.failure().as_deref(), Some("still offline"));
    assert_eq!(rig.recognizers.lock().unwrap().made.len(), 2);
    rig.hear(2, 0.9);
    assert_eq!(rig.recognizers.lock().unwrap().made.len(), 2);
    rig.hear(11, 0.1);
    assert_eq!(rig.turns()[0].text, "hello world");
    assert_eq!(rig.failure().as_deref(), Some("still offline"));
    // The next turn from Waiting clears the error and allows one replacement again.
    rig.core.handle(Event::ReplyEnded);
    rig.pump();
    rig.hear(3, 0.9);
    assert_eq!(rig.failure(), None);
    assert_eq!(rig.recognizers.lock().unwrap().made.len(), 3);
    rig.recognized(SpeechEvent::Failed("again".to_owned()));
    assert_eq!(rig.failure().as_deref(), Some("again"));
    assert_eq!(rig.recognizers.lock().unwrap().made.len(), 4);
}

#[test]
fn a_probe_failure_after_partial_text_replaces_once_and_keeps_the_error() {
    let mut rig = Rig::started();
    rig.say("hi");
    rig.replied("hello world today. More", false, "m1");
    rig.hear(11, 0.9);
    assert_eq!(rig.phase(), VoiceTurnPhase::Probing);
    rig.recognized(SpeechEvent::Partial("hello".to_owned()));
    assert_eq!(rig.phase(), VoiceTurnPhase::Probing);
    let before = rig.recognizers.lock().unwrap().made.len();
    rig.recognized(SpeechEvent::Failed("offline".to_owned()));
    assert_eq!(rig.phase(), VoiceTurnPhase::Hearing);
    assert_eq!(rig.failure().as_deref(), Some("offline"));
    assert_eq!(rig.recognizers.lock().unwrap().made.len(), before + 1);
    assert_eq!(rig.status.lock().unwrap().partial_transcript, "hello");
    rig.recognized(SpeechEvent::Failed("still offline".to_owned()));
    assert_eq!(rig.recognizers.lock().unwrap().made.len(), before + 1);
    assert_eq!(rig.failure().as_deref(), Some("still offline"));
    rig.hear(11, 0.1);
    assert_eq!(rig.turns().last().unwrap().text, "hello");
    assert_eq!(rig.failure().as_deref(), Some("still offline"));
}

#[test]
fn partial_transcript_keeps_carried_words_when_a_recognizer_restarts_mid_turn() {
    let mut rig = Rig::started();
    rig.hear(3, 0.9);
    rig.recognized(SpeechEvent::Partial("first part".to_owned()));
    rig.recognized(SpeechEvent::Final("first part".to_owned()));
    assert_eq!(rig.recognizers.lock().unwrap().made.len(), 2);
    assert_eq!(rig.status.lock().unwrap().partial_transcript, "first part");
    rig.recognized(SpeechEvent::Partial("second part".to_owned()));
    assert_eq!(
        rig.status.lock().unwrap().partial_transcript,
        "first part second part"
    );
    rig.hear(11, 0.1);
    rig.recognized(SpeechEvent::Final("second part".to_owned()));
    assert_eq!(rig.turns()[0].text, "first part second part");
}

#[test]
fn interrupt_while_first_sentence_synthesizes_in_waiting_cancels_reply() {
    let mut rig = Rig::new();
    rig.start_as(false).unwrap();
    rig.workers.deferred.store(true, Ordering::Relaxed);
    rig.replied(
        "First sentence here. Second sentence here. Third sentence here.",
        true,
        "m1",
    );
    assert_eq!(rig.phase(), VoiceTurnPhase::Waiting);
    assert_eq!(rig.workers.queued.lock().unwrap().len(), 2);

    rig.core.handle(Event::Interrupt);
    assert_eq!(rig.cancelled.load(Ordering::Relaxed), 1);
    for work in std::mem::take(&mut *rig.workers.queued.lock().unwrap()) {
        work();
    }
    rig.pump();
    assert_eq!(rig.played(), 0);
    assert_eq!(rig.phase(), VoiceTurnPhase::Waiting);
    assert_eq!(rig.voice.spoken.lock().unwrap().len(), 2);

    // Interrupt in Waiting with nothing synthesizing does not cancel or drop the next reply.
    rig.workers.deferred.store(false, Ordering::Relaxed);
    rig.core.handle(Event::Interrupt);
    assert_eq!(rig.cancelled.load(Ordering::Relaxed), 1);
    rig.replied("Next reply plays cleanly.", true, "m2");
    assert_eq!(rig.played(), 1);
    assert_eq!(rig.phase(), VoiceTurnPhase::Playing);
}

#[test]
fn reply_ended_closes_unfinished_replies_so_half_duplex_returns_to_waiting() {
    let mut rig = Rig::started_with(
        VoiceLoopOptions::half_duplex().turn,
        Arc::new(crate::front_end::SilenceEndOfTurn),
    );
    // Partial reply with no complete sentence yet: ReplyEnded frees WaitingReply.
    rig.say("first");
    rig.replied("Starting", false, "m1");
    assert_eq!(rig.phase(), VoiceTurnPhase::WaitingReply);
    rig.core.handle(Event::ReplyEnded);
    assert_eq!(rig.phase(), VoiceTurnPhase::Waiting);

    // Partial reply with a spoken sentence: once playback finishes, half-duplex returns to Waiting.
    rig.say("second");
    rig.replied("First sentence is long enough. More", false, "m2");
    assert_eq!(rig.phase(), VoiceTurnPhase::Playing);
    rig.core.handle(Event::ReplyEnded);
    rig.finish_playback();
    assert_eq!(rig.phase(), VoiceTurnPhase::Waiting);
}
