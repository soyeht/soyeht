//! A loop whose thread is busy elsewhere, or gone, while the pane and the devices go on talking to it: what waits
//! in its mailbox is the latest of each message, the microphone's buffers are the only thing dropped, a stop is
//! never lost, and a loop that cannot be built or dies says so.

use super::core::{Event, VOICE_PANICKED};
use super::fakes::*;
use super::tests::eventually;
use super::*;
use crate::front_end::FRAME_SAMPLES;
use std::sync::atomic::{AtomicBool, Ordering};

/// A loop whose thread is held in its first redraw while the microphone fills the mailbox, as a
/// voice or a device that blocks it would hold it; `release` lets it go on. The buffers are loud:
/// heard, they would begin a turn and start a recognizer.
fn loop_held_behind_a_full_mailbox() -> (VoiceLoop, Fakes, mpsc::Sender<()>) {
    let (release, held) = mpsc::channel::<()>();
    let fakes = Fakes::new();
    fakes.level.store(900, Ordering::Relaxed);
    let ports = fakes.ports();
    let first = AtomicBool::new(true);
    let handle = VoiceLoop::spawn(
        move || Ok(ports),
        VoiceLoopOptions::half_duplex(),
        hooks_that_notice(move || {
            if first.swap(false, Ordering::Relaxed) {
                held.recv().unwrap_or_default();
            }
        }),
    )
    .unwrap();
    handle.start();
    eventually(|| fakes.mic.lock().unwrap().sink.is_some());
    let sink = fakes.mic.lock().unwrap().sink.clone().unwrap();
    for _ in 0..MAILBOX_AUDIO_BUFFERS + 500 {
        sink.samples(vec![0.0; FRAME_SAMPLES]);
    }
    (handle, fakes, release)
}

#[test]
fn a_stop_and_a_drop_reach_a_loop_that_is_far_behind() {
    // The loud buffers that wait behind the stop are not heard: no recognizer is ever made.
    let (handle, fakes, release) = loop_held_behind_a_full_mailbox();
    handle.stop();
    release.send(()).unwrap();
    eventually(|| fakes.mic.lock().unwrap().stopped >= 1);
    assert_eq!(handle.status().phase, VoiceTurnPhase::Off);
    assert!(fakes.recognizers.lock().unwrap().made.is_empty());
    let (handle, fakes, release) = loop_held_behind_a_full_mailbox();
    drop(handle);
    release.send(()).unwrap();
    eventually(|| fakes.mic.lock().unwrap().stopped >= 1);
    assert!(fakes.recognizers.lock().unwrap().made.is_empty());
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
        rig.events
            .try_iter()
            .filter(|event| matches!(event, Event::Replies))
            .count(),
        1
    );
    let latest = rig.mailbox.take_replies(0);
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
        rig.events
            .try_iter()
            .filter(|event| matches!(event, Event::AudioFailed { .. }))
            .count(),
        1
    );
}

#[test]
fn what_the_avatar_said_before_a_stop_is_not_spoken_after_it() {
    let rig = Rig::started();
    rig.mailbox.reply("Good morning, how are you?", false, "m1");
    rig.mailbox.note_stop();
    let stops = rig.mailbox.stops();
    assert!(rig.mailbox.take_replies(stops).is_empty());
    // The announcement that was already in the mailbox finds nothing to read.
    rig.mailbox
        .reply("Another message that is long enough.", true, "m2");
    assert_eq!(rig.mailbox.take_replies(stops).len(), 1);
}

#[test]
fn a_reply_after_a_stop_and_start_while_behind_is_spoken() {
    let mut rig = Rig::started();
    rig.mailbox.reply("Old reply before the stop.", true, "m1");
    rig.mailbox.note_stop();
    rig.mailbox.post(Event::Stop);
    rig.mailbox.post(Event::Start {
        listening: true,
        stops: rig.mailbox.stops(),
    });
    rig.mailbox.reply("New reply after the start.", true, "m2");
    rig.pump();
    assert_eq!(rig.phase(), VoiceTurnPhase::Playing);
    assert_eq!(
        rig.status.lock().unwrap().current_sentence.as_deref(),
        Some("New reply after the start.")
    );
    assert_eq!(
        *rig.voice.spoken.lock().unwrap(),
        ["New reply after the start."]
    );
    rig.finish_playback();
    assert_eq!(rig.phase(), VoiceTurnPhase::Waiting);
}

#[test]
fn the_speech_spoken_while_the_probe_is_read_is_heard_by_the_next_recognizer() {
    // The probe is finished at the limit and works for a while; the person talks on. The recognizer
    // that starts for the rest is fed from the moment the first was told to finish, not from the
    // moment its words came.
    let mut rig = Rig::started();
    rig.say("run the tests");
    rig.hear(70, 0.9);
    let probe = rig.recognizer();
    assert!(probe.lock().unwrap().finished);
    rig.hear(40, 0.9);
    rig.recognized(SpeechEvent::Final("stop and do this instead".to_owned()));
    assert_eq!(rig.phase(), VoiceTurnPhase::Hearing);
    assert_eq!(rig.recognizers.lock().unwrap().made.len(), 3);
    let next = rig.recognizer();
    // The next frame brings it the audio from before its start, which is kept.
    rig.hear(1, 0.9);
    assert!(next.lock().unwrap().fed.len() >= 40 * FRAME_SAMPLES);
}

#[test]
fn what_a_stopped_microphone_had_queued_is_not_heard_by_the_next_start() {
    let mut rig = Rig::started();
    let old = rig.mic.lock().unwrap().sink.clone().unwrap();
    // Loud audio of the first microphone waits in the mailbox behind the stop and the new start.
    rig.level.store(900, Ordering::Relaxed);
    old.samples(vec![0.0; 4 * FRAME_SAMPLES]);
    rig.core.handle(Event::Stop);
    rig.start().unwrap();
    rig.pump();
    assert_eq!(rig.phase(), VoiceTurnPhase::Waiting);
    assert!(rig.recognizers.lock().unwrap().made.is_empty());
}

/// The status of a loop whose thread ended in building its ports, once the pane was told.
fn status_of_a_loop_that_ended(
    ports: impl FnOnce() -> Result<VoicePorts, SetupFailure> + Send + 'static,
) -> LoopStatus {
    let (changed, told) = mpsc::channel();
    let handle = VoiceLoop::spawn(
        ports,
        VoiceLoopOptions::half_duplex(),
        hooks_that_notice(move || {
            changed.send(()).unwrap_or_default();
        }),
    )
    .unwrap();
    told.recv_timeout(Duration::from_secs(10)).unwrap();
    // What the pane says to a loop that has ended is dropped, not waited for.
    handle.start();
    handle.reply_updated("Good morning, how are you?", true, "m1");
    handle.stop();
    handle.status()
}

#[test]
fn ports_that_cannot_be_built_are_the_failure_and_the_loop_stays_off() {
    let status =
        status_of_a_loop_that_ended(|| Err("Install the voice model first.".to_owned().into()));
    assert_eq!(status.phase, VoiceTurnPhase::Off);
    assert_eq!(
        status.failure.as_deref(),
        Some("Install the voice model first.")
    );
}

#[test]
fn a_loop_whose_thread_panics_is_off_with_a_failure_and_the_pane_is_told() {
    let status = status_of_a_loop_that_ended(|| panic!("a model panicked"));
    assert_eq!(status.phase, VoiceTurnPhase::Off);
    assert_eq!(status.failure.as_deref(), Some(LOOP_DIED));
}

#[test]
fn a_hook_that_panics_on_a_thread_that_is_dying_does_not_abort_the_process() {
    // The loop's thread dies in its first call of the pane's hook, which panics again when the guard
    // calls it: caught, so the process lives and the status says the loop is gone.
    let handle = VoiceLoop::spawn(
        || Err("Install the voice model first.".to_owned().into()),
        VoiceLoopOptions::half_duplex(),
        hooks_that_notice(|| panic!("the pane's hook failed")),
    )
    .unwrap();
    eventually(|| handle.status().failure.as_deref() == Some(LOOP_DIED));
    assert_eq!(handle.status().phase, VoiceTurnPhase::Off);
}

#[test]
fn a_voice_that_panics_on_the_real_worker_thread_is_logged_reported_and_the_next_sentence_is_spoken()
 {
    // The loop as the app runs it: its own thread, and the worker threads that `Threads` starts. The
    // log of this process goes to a file, for the line to be read.
    let folder = std::env::temp_dir().join(format!("soyeht-voice-panic-{}", std::process::id()));
    let log = folder.join("voice.log");
    soyeht_platform::log::to_file(&log).unwrap();
    let fakes = Fakes::new();
    *fakes.voice.panic_on.lock().unwrap() = Some("First sentence is fine, it is long.".to_owned());
    let ports = fakes.ports();
    let handle = VoiceLoop::spawn(
        move || Ok(ports),
        VoiceLoopOptions::half_duplex(),
        hooks_that_notice(|| {}),
    )
    .unwrap();
    handle.start_speaking();
    eventually(|| handle.status().phase == VoiceTurnPhase::Waiting);
    handle.reply_updated(
        "First sentence is fine, it is long. Second sentence follows right after that.",
        true,
        "m",
    );
    // The sentence that died answered the loop, which went on to the next and spoke it.
    eventually(|| fakes.speaker.lock().unwrap().played.len() == 1);
    let status = handle.status();
    assert_eq!(status.failure.as_deref(), Some(VOICE_PANICKED));
    assert_ne!(status.phase, VoiceTurnPhase::Off);
    eventually(|| {
        std::fs::read_to_string(&log).is_ok_and(|lines| lines.contains("voice.work_panicked"))
    });
}
