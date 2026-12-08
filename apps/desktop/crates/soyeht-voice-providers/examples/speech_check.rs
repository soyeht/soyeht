//! Installs the two speech models into a folder, listens to a WAV file and speaks a text to another,
//! for a person or an agent to run where a new system or a new pinned file needs checking:
//!
//!     cargo run --release -p soyeht-voice-providers --example speech_check -- FOLDER \
//!         [--install] [--library LIB] [--stt FILE.wav[:LANGUAGE]]... [--tts "TEXT|VOICE|OUT.wav"]...
//!
//! `FOLDER` is the folder **above** the store's root: the store is `FOLDER/models` and the keys
//! `FOLDER/keys`. The app's is `<engine data folder>/voice`, so the models land where the app reads
//! them (`voice/models`). (The `install_check` example of `soyeht-voice-models` takes the store's root
//! itself, `<engine data folder>/voice/models`: one folder for both nests the models one level too deep.)
//!
//! `--install` downloads about 370 MB (the models and, with no `--library`, the ONNX Runtime of this
//! system) and keeps only what the catalogue pins. With `--library` the models are loaded directly on
//! that runtime library (a system the app does not run on, such as the Mac this is developed on);
//! without it they go through the catalogue, as the app's loop gets them. Each recognition and each
//! voice prints its time and its real-time factor (time taken over the length of the audio). The WAV
//! files must be 16 kHz.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use soyeht_voice::{CancelToken, FRAME_SAMPLES, RecognitionSink, SpeechEvent, SpeechSession};
use soyeht_voice_models::speech_catalogue::{KOKORO, WHISPER_SMALL};
use soyeht_voice_models::{KOKORO_SAMPLE_RATE, Kokoro, SpeechModel, VoiceModelStore, Whisper};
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

/// What the command line asks for.
struct Job {
    folder: PathBuf,
    install: bool,
    library: Option<PathBuf>,
    listen: Vec<String>,
    speak: Vec<String>,
}

fn parse() -> Option<Job> {
    let mut args = std::env::args().skip(1);
    let mut job = Job {
        folder: PathBuf::from(args.next()?),
        install: false,
        library: None,
        listen: Vec::new(),
        speak: Vec::new(),
    };
    while let Some(flag) = args.next() {
        if flag == "--install" {
            job.install = true;
            continue;
        }
        let value = args.next()?;
        match flag.as_str() {
            "--library" => job.library = Some(PathBuf::from(value)),
            "--stt" => job.listen.push(value),
            "--tts" => job.speak.push(value),
            _ => return None,
        }
    }
    Some(job)
}

/// Fetches what the catalogue pins, and says how long it took.
fn install(store: &VoiceModelStore, with_runtime: bool) {
    let started = Instant::now();
    if with_runtime {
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

/// What the voice screen would show about each provider.
fn list(catalogue: &VoiceCatalogue) {
    for provider in catalogue.recognizers() {
        println!(
            "recognizer {} ({}): {:?}, installed {}",
            provider.info.id,
            provider.info.name,
            catalogue.recognizer_availability(provider),
            provider
                .info
                .model
                .is_none_or(|model| catalogue.is_installed(model))
        );
    }
    for provider in catalogue.synthesizers() {
        println!(
            "voice {} ({}): {:?}, {} voices",
            provider.info.id,
            provider.info.name,
            catalogue.synthesizer_availability(provider),
            provider.voices.len()
        );
    }
}

/// The models, loaded directly on a runtime library.
type Direct = (Whisper, Kokoro);

/// Listens to `FILE.wav[:LANGUAGE]`; false when it failed.
fn listen(job: &str, direct: Option<&Direct>, catalogue: &VoiceCatalogue) -> bool {
    let (path, language) = job
        .split_once(':')
        .map_or((job, None), |(path, language)| (path, Some(language)));
    let audio = wav::decode(&std::fs::read(path).unwrap()).unwrap();
    assert_eq!(audio.sample_rate, 16_000, "{path} is not 16 kHz");
    let seconds = audio.samples.len() as f64 / 16_000.0;
    let started = Instant::now();
    let text = match direct {
        Some((whisper, _)) => whisper
            .transcribe(&audio.samples, language, &|| false)
            .map_err(|error| error.to_string()),
        None => listen_through(catalogue, &audio.samples, language),
    };
    let took = started.elapsed().as_secs_f64();
    println!(
        "stt {path} ({seconds:.1} s) in {took:.2} s, rtf {:.3}: {text:?}",
        took / seconds
    );
    text.is_ok()
}

/// Speaks `TEXT|VOICE|OUT.wav`; false when it failed.
fn speak(job: &str, direct: Option<&Direct>, catalogue: &VoiceCatalogue) -> bool {
    let parts: Vec<&str> = job.split('|').collect();
    let [text, voice, out] = parts[..] else {
        return false;
    };
    let started = Instant::now();
    let spoken = match direct {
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
            true
        }
        Err(error) => {
            println!("tts failed: {error}");
            false
        }
    }
}

fn main() -> ExitCode {
    let Some(job) = parse() else {
        return usage();
    };
    let store = Arc::new(VoiceModelStore::new(job.folder.join("models")));
    if job.install {
        install(&store, job.library.is_none());
    }
    let direct = job.library.as_ref().map(|library| {
        let load = Instant::now();
        let whisper = Whisper::load_from_library(library, &store).unwrap();
        let kokoro = Kokoro::load_from_library(library, &store).unwrap();
        println!("load both: {:.2} s", load.elapsed().as_secs_f64());
        (whisper, kokoro)
    });
    let catalogue = VoiceCatalogue::new(
        store.clone(),
        Arc::new(FileKeyVault::new(job.folder.join("keys"))),
        &[],
    );
    list(&catalogue);
    let mut ok = true;
    for item in &job.listen {
        ok &= listen(item, direct.as_ref(), &catalogue);
    }
    for item in &job.speak {
        ok &= speak(item, direct.as_ref(), &catalogue);
    }
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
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
    for chunk in audio.chunks(FRAME_SAMPLES) {
        recognizer.feed(chunk);
    }
    recognizer.finish();
    match receiver.recv_timeout(std::time::Duration::from_secs(120)) {
        Ok(SpeechEvent::Final(text)) => Ok(text),
        Ok(SpeechEvent::Failed(reason)) => Err(reason),
        other => Err(format!("no answer: {other:?}")),
    }
}
