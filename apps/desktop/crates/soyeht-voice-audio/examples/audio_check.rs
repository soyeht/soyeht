//! A short real capture and playback on this machine, for a person or an agent to run where the
//! audio devices are (a virtual machine, a new system):
//!
//!     cargo run -p soyeht-voice-audio --example audio_check
//!
//! It records two seconds from the default microphone and prints what arrived, then plays a one
//! second tone on the default loudspeaker and prints how far the playback got. Nothing is written
//! to disk. It exits 0 when both worked and 1 with the reason when one did not.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use soyeht_voice::{MicSink, Microphone, PlaybackDone, Speaker, SynthesizedSpeech};
use soyeht_voice_audio::{CpalMicrophone, CpalSpeaker};
use std::process::ExitCode;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn main() -> ExitCode {
    let microphone_worked = check_microphone();
    let speaker_worked = check_speaker();
    if microphone_worked && speaker_worked {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Two seconds from the default microphone: how many samples arrived, and how loud.
fn check_microphone() -> bool {
    let heard = Arc::new(Mutex::new(Vec::<f32>::new()));
    let failure = Arc::new(Mutex::new(None));
    let (collect, failed) = (heard.clone(), failure.clone());
    let mut microphone = CpalMicrophone::default();
    let sink = MicSink::new(
        move |samples| collect.lock().unwrap().extend(samples),
        move |error| *failed.lock().unwrap() = Some(error),
    );
    if let Err(error) = microphone.start(sink) {
        println!("microphone: cannot start: {error} ({})", error.kind());
        // The button the window shows beside that line, where the system has a page for it.
        if let Some(remedy) = error
            .help()
            .and_then(|help| help.remedy(soyeht_voice::System::current()))
        {
            println!("button: \"{}\" opens {}", remedy.label, remedy.address);
        }
        return false;
    }
    std::thread::sleep(Duration::from_secs(2));
    microphone.stop();
    let samples = heard.lock().unwrap().clone();
    let peak = samples
        .iter()
        .fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
    let rms = (samples.iter().map(|s| s * s).sum::<f32>() / samples.len().max(1) as f32).sqrt();
    println!(
        "microphone: {} samples at 16 kHz in 2 s ({:.2} s of audio), peak {peak:.4}, rms {rms:.4}, failure {:?}",
        samples.len(),
        samples.len() as f64 / 16_000.0,
        failure.lock().unwrap()
    );
    samples.len() > 16_000 && failure.lock().unwrap().is_none()
}

/// A one second tone on the default loudspeaker: whether it played to its end.
fn check_speaker() -> bool {
    let tone: Vec<f32> = (0..24_000)
        .map(|index| 0.2 * (2.0 * std::f32::consts::PI * 440.0 * index as f32 / 24_000.0).sin())
        .collect();
    let speech = Arc::new(SynthesizedSpeech {
        samples: tone,
        sample_rate: 24_000,
        timings: Vec::new(),
    });
    let mut speaker = CpalSpeaker::default();
    let (ended, ending) = mpsc::channel();
    let done = PlaybackDone::new(move |result| ended.send(result).unwrap());
    if let Err(error) = speaker.play(speech, done) {
        println!("speaker: cannot play: {error} ({})", error.kind());
        return false;
    }
    let mut position = 0.0;
    let result = loop {
        match ending.recv_timeout(Duration::from_millis(250)) {
            Ok(result) => break Some(result),
            Err(mpsc::RecvTimeoutError::Timeout) if position < 5.0 => position = speaker.position(),
            Err(mpsc::RecvTimeoutError::Disconnected) => break None,
            Err(mpsc::RecvTimeoutError::Timeout) => break None,
        }
    };
    println!(
        "speaker: playback ended with {result:?}, position {:.2} s of 1.00 s",
        speaker.position().max(position)
    );
    speaker.stop();
    matches!(result, Some(Ok(())))
}
