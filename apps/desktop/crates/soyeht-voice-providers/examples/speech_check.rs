//! Installs the two speech models into a folder, listens to a WAV file and speaks a text to another,
//! for a person or an agent to run where a new system or a new pinned file needs checking:
//!
//!     cargo run --release -p soyeht-voice-providers --example speech_check -- FOLDER \
//!         [--install] [--library LIB] [--stt FILE.wav[:LANGUAGE]]... [--tts "TEXT|VOICE|OUT.wav"]...
//!
//! `--install` downloads about 370 MB (the models and, with no `--library`, the ONNX Runtime of this
//! system) and keeps only what the catalogue pins. With `--library` the models are loaded directly on
//! that runtime library (a system the app does not run on, such as the Mac this is developed on);
//! without it they go through the catalogue, as the app's loop gets them. Each recognition and each
//! voice prints its time and its real-time factor (time taken over the length of the audio). The WAV
//! files must be 16 kHz.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use soyeht_voice::{CancelToken, RecognitionSink, SpeechEvent, SpeechSession};
use soyeht_voice_models::speech_catalogue::{KOKORO, WHISPER_SMALL};
use soyeht_voice_models::{KOKORO_SAMPLE_RATE, Kokoro, VoiceModelStore, Whisper};
use soyeht_voice_providers::{FileKeyVault, VoiceCatalogue, wav};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Instant;

fn usage() -> ExitCode {
    println!(
        "usage: speech_check FOLDER [--install] [--library LIB] [--stt FILE.wav[:LANGUAGE]]... [--tts \"TEXT|VOICE|OUT.wav\"]..."
    );
    ExitCode::FAILURE
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let Some(folder) = args.next().map(PathBuf::from) else {
        return usage();
    };
    let (mut install, mut library) = (false, None);
    let (mut listen, mut speak) = (Vec::new(), Vec::new());
    while let Some(flag) = args.next() {
        if flag == "--install" {
            install = true;
            continue;
        }
        let Some(value) = args.next() else {
            return usage();
        };
        match flag.as_str() {
            "--library" => library = Some(PathBuf::from(value)),
            "--stt" => listen.push(value),
            "--tts" => speak.push(value),
            _ => return usage(),
        }
    }
    let store = Arc::new(VoiceModelStore::new(folder.join("models")));
    if install {
        let started = Instant::now();
        if library.is_none() {
            println!("install runtime: {:?}", store.install_runtime(&mut |_| {}));
        }
        let mut last = 0;
        for model in [&WHISPER_SMALL, &KOKORO] {
            let result = store.install(model, &mut |share| {
                let percent = (share * 100.0) as u32;
                if percent / 25 != last / 25 {
                    println!("  {} {percent}%", model.id);
                }
                last = percent;
            });
            println!("install {}: {result:?}", model.id);
        }
        println!("installed in {:.1} s", started.elapsed().as_secs_f64());
    }
    let mut failed = false;
    // The models, directly on a library or through the catalogue.
    let direct = library.as_ref().map(|library| {
        let load = Instant::now();
        let whisper = Whisper::load_from_library(library, &store).unwrap();
        let kokoro = Kokoro::load_from_library(library, &store).unwrap();
        println!("load both: {:.2} s", load.elapsed().as_secs_f64());
        (whisper, kokoro)
    });
    let catalogue = VoiceCatalogue::new(
        store.clone(),
        Arc::new(FileKeyVault::new(folder.join("keys"))),
        &[],
    );
    for provider in catalogue.recognizers() {
        println!(
            "recognizer {} ({}): {:?}, installed {}, needs an install {}",
            provider.info.id,
            provider.info.name,
            catalogue.recognizer_availability(provider),
            provider
                .info
                .model
                .is_none_or(|model| catalogue.is_installed(model)),
            provider.info.requires_install()
        );
    }
    for provider in catalogue.synthesizers() {
        println!(
            "voice {} ({}): {:?}, {} voices, needs an install {}",
            provider.info.id,
            provider.info.name,
            catalogue.synthesizer_availability(provider),
            provider.voices.len(),
            provider.info.requires_install()
        );
    }
    for job in &listen {
        let (path, language) = job
            .split_once(':')
            .map_or((job.as_str(), None), |(path, language)| {
                (path, Some(language))
            });
        let audio = wav::decode(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!(audio.sample_rate, 16_000, "{path} is not 16 kHz");
        let seconds = audio.samples.len() as f64 / 16_000.0;
        let started = Instant::now();
        let text = match &direct {
            Some((whisper, _)) => whisper
                .transcribe(&audio.samples, language, &|| false)
                .map_err(|error| error.to_string()),
            None => listen_through(&catalogue, &audio.samples, language),
        };
        let took = started.elapsed().as_secs_f64();
        println!(
            "stt {path} ({seconds:.1} s) in {took:.2} s, rtf {:.3}: {text:?}",
            took / seconds
        );
        failed |= text.is_err();
    }
    for job in &speak {
        let parts: Vec<&str> = job.split('|').collect();
        let [text, voice, out] = parts[..] else {
            return usage();
        };
        let started = Instant::now();
        let spoken = match &direct {
            Some((_, kokoro)) => kokoro
                .synthesize(text, voice, 1.0, &|| false)
                .map_err(|error| error.to_string()),
            None => catalogue
                .synthesizing("kokoro", Some(voice), None, 1.0)
                .map_err(|error| error.to_string())
                .and_then(|voice| {
                    voice
                        .synthesize(text, &CancelToken::default())
                        .map(|speech| speech.samples)
                        .map_err(|error| error.to_string())
                }),
        };
        let took = started.elapsed().as_secs_f64();
        match spoken {
            Ok(samples) => {
                let seconds = samples.len() as f64 / f64::from(KOKORO_SAMPLE_RATE);
                println!(
                    "tts {voice} {seconds:.1} s of audio in {took:.2} s, rtf {:.3}",
                    took / seconds
                );
                std::fs::write(out, wav::encode(&samples, KOKORO_SAMPLE_RATE)).unwrap();
            }
            Err(error) => {
                println!("tts failed: {error}");
                failed = true;
            }
        }
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// The words of `audio` as the loop gets them: a recognizer from the catalogue, fed and finished.
fn listen_through(
    catalogue: &VoiceCatalogue,
    audio: &[f32],
    language: Option<&str>,
) -> Result<String, String> {
    let mut recognizing = catalogue
        .recognizing("whisper-small")
        .map_err(|error| error.to_string())?;
    let (sender, receiver) = std::sync::mpsc::channel();
    let sink = RecognitionSink::new(move |event| drop(sender.send(event)));
    let session = SpeechSession {
        language: language.map(str::to_owned),
        vocabulary: Vec::new(),
    };
    let mut recognizer = recognizing
        .start(&session, sink)
        .map_err(|error| error.to_string())?;
    for chunk in audio.chunks(512) {
        recognizer.feed(chunk);
    }
    recognizer.finish();
    match receiver.recv_timeout(std::time::Duration::from_secs(120)) {
        Ok(SpeechEvent::Final(text)) => Ok(text),
        Ok(SpeechEvent::Failed(reason)) => Err(reason),
        other => Err(format!("no answer: {other:?}")),
    }
}
