//! The voice models of the Windows and Linux app, on the ONNX Runtime (ADR 0166, slices 8a and 8b). The
//! two of the loop (slice 8a): Silero VAD (the speech probability of every 32 ms of audio) and Smart Turn (whether the person has
//! finished, from the sound of the last eight seconds). They are the ONNX files of the same two
//! versions the Apple clients run as CoreML models, and what the clients share is the vectors
//! (`contracts/vectors/voice-front-end.json`), not the files.
//!
//! Both models, and the runtime they run on, are opt-in: nothing is downloaded before the person asks
//! (`VoiceModelStore::install`), each file is fetched at a pinned address and checked against its size
//! and SHA-256 (`catalogue`), and an installed model loads from disk with no network. A model that is
//! not installed, or a runtime that will not load, is not an error of the loop: it uses the loudness
//! detector and the pause alone (`soyeht-voice`), as the Apple clients do.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod catalogue;
mod install;
mod kokoro;
mod loaded;
mod mel;
#[cfg(test)]
mod real_models_tests;
#[cfg(test)]
mod reference_tests;
mod runtime;
mod silero;
mod smart_turn;
pub mod speech_catalogue;
mod speech_error;
mod speech_model;
mod whisper;
mod whisper_text;

pub use install::{
    InstallError, REDIRECTS, RuntimeDownload, VoiceModelStore, install_failure_text,
};
pub use kokoro::{Kokoro, SAMPLE_RATE as KOKORO_SAMPLE_RATE, voice_ids as kokoro_voice_ids};
pub use loaded::{LoadedModels, load_installed_models};
pub use runtime::{RuntimeError, installed_environment};
pub use silero::SileroVoiceActivity;
pub use smart_turn::SmartTurnEndOfTurn;
pub use speech_error::SpeechModelError;
pub use speech_model::SpeechModel;
pub use whisper::Whisper;
