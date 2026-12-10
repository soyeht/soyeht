//! The providers of the voice loop on Windows and Linux (ADR 0166, slice 8b; contract 20, section 9):
//! what listens (Whisper small on this device, or a cloud provider the person added) and what speaks
//! (Kokoro in English on this device, or the same cloud provider), as the ports of `soyeht-voice`'s
//! loop, with the catalogue the voice screen is made from.
//!
//! The cloud adapters speak the OpenAI-compatible audio endpoints (a base URL, a key, a model), which
//! covers OpenAI, Groq and the many that copy the shape, through the system's `curl` run by the bounded
//! runner. The key stays in a file only the person can read, never in a setting, never on a command
//! line and never in a log. The rules of the configuration, of the requests, of the files and of the
//! errors are the Apple clients' (`CloudSpeech...` of `apps/shared`), and both pass the cases of
//! `contracts/vectors/voice-providers.json`.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

mod catalogue;
mod cloud;
mod descriptor;
mod ports;
mod vault;
pub mod wav;

pub use catalogue::{ProviderError, VoiceCatalogue};
pub use cloud::{
    Body, CloudProviderStore, CloudRequests, CloudSpeechConfiguration, CloudSpeechError,
    CloudSpeechForm, CurlTransport, FormFile, MAXIMUM_RECORDING_SECONDS, Post, Reply, Transport,
    clamp_speed, deadline, default_languages, primary_language, prompt, slug,
};
pub use descriptor::{
    Availability, CloudPayload, CloudProviderInfo, ProviderInfo, ProviderLicense,
    RecognizerProvider, SpeechVoice, SynthesizerProvider, cloud_disclosure, research_label,
};
pub use ports::BufferedRecognizing;
pub use vault::{FileKeyVault, KeyFailure, ProviderKeyVault};
