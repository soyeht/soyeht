//! A loop whose thread is busy elsewhere while the pane and the devices go on talking to it: what waits in its
//! mailbox is the latest of each message, the microphone's buffers are the only thing dropped, and a stop is
//! never lost.

use super::core::Event;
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
    assert!(rig.mailbox.take_replies().is_empty());
    // The announcement that was already in the mailbox finds nothing to read.
    rig.mailbox
        .reply("Another message that is long enough.", true, "m2");
    assert_eq!(rig.mailbox.take_replies().len(), 1);
}
