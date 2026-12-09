//! Installs the voice models and the ONNX Runtime of this system into a folder, loads them and asks
//! each a question, for a person or an agent to run where a new system or a new pinned file needs
//! checking:
//!
//!     cargo run --release -p soyeht-voice-models --example install_check -- FOLDER
//!
//! `FOLDER` is the store's own root, the folder the app reads: the runtime and the two models go
//! directly under it (`FOLDER/onnxruntime-...`, `FOLDER/silero-vad-...`). The app's is
//! `<engine data folder>/voice/models`. (The `speech_check` example of `soyeht-voice-providers` takes
//! the folder above this one and adds `models` itself: give it `<engine data folder>/voice`.)
//!
//! It downloads about 40 MB (the three pinned files and the runtime's wheel), keeps only what the
//! catalogue pins, and exits 0 when both models loaded and answered.
//!
//! **On Windows, run the built program under another name** (copy `install_check.exe` to, say,
//! `models_probe.exe`): Windows' installer detection treats an executable whose name holds "install"
//! as one that needs elevation, and refuses to start it from a normal shell (error 740, "The requested
//! operation requires elevation"). Nothing in the program asks for more than the person's own rights.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use soyeht_voice::FRAME_SAMPLES;
use soyeht_voice_models::catalogue::{SILERO_VAD, SMART_TURN};
use soyeht_voice_models::{VoiceModelStore, load_installed_models};
use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let Some(folder) = std::env::args_os().nth(1).map(PathBuf::from) else {
        println!("usage: install_check FOLDER");
        return ExitCode::FAILURE;
    };
    let store = VoiceModelStore::new(folder);
    let started = std::time::Instant::now();
    let steps: [(&str, Result<(), soyeht_voice_models::InstallError>); 3] = [
        ("runtime", store.install_runtime(&mut |_| {})),
        ("silero", store.install(&SILERO_VAD, &mut |_| {})),
        ("smart turn", store.install(&SMART_TURN, &mut |_| {})),
    ];
    for (name, result) in &steps {
        println!("install {name}: {result:?}");
    }
    println!("installed in {:.1} s", started.elapsed().as_secs_f64());
    let mut loaded = load_installed_models(&store);
    println!("load notes: {:?}", loaded.notes);
    // A frame of a 200 Hz tone, then of silence, and a turn of two seconds of the tone.
    let tone: Vec<f32> = (0..FRAME_SAMPLES * 40)
        .map(|index| 0.3 * (2.0 * std::f32::consts::PI * 200.0 * index as f32 / 16_000.0).sin())
        .collect();
    let speech = loaded.activity.probability(&tone[..FRAME_SAMPLES]).unwrap();
    let silence = loaded.activity.probability(&[0.0; FRAME_SAMPLES]).unwrap();
    println!("voice activity: tone {speech:.4}, silence {silence:.4}");
    let begin = std::time::Instant::now();
    let complete = loaded.end_of_turn.is_complete(&tone);
    println!(
        "end of turn on a tone: {complete:?} in {:?}",
        begin.elapsed()
    );
    if steps.iter().all(|(_, result)| result.is_ok()) && loaded.notes.is_empty() && complete.is_ok()
    {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
