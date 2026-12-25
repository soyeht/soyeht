//! The microphone and the loudspeaker of the voice loop on the Windows and Linux app (ADR 0166,
//! slice 8a), through cpal: WASAPI on Windows, ALSA on Linux. The loop (`soyeht-voice`) names what it
//! needs as `Microphone` and `Speaker`; this crate is the one place that talks to the system's
//! audio, behind the same two types on every system. A system that has no audio the app can use
//! answers `AudioError::Unsupported`.
//!
//! Half duplex: nothing here cancels the echo of the loudspeaker, so the loop does not listen while
//! the avatar speaks (`VoiceLoopOptions::half_duplex`), and headphones are recommended.
//!
//! Every call that opens or closes a stream runs on a thread of this crate's own (`line`), and a
//! start has a deadline, so whoever wants a stream, or lets one go, is never held by the system. A
//! caller holds only a handle of its stream, so the two types are `Send` and the loop may own them.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

mod capture;
mod device;
#[cfg(test)]
mod held_tests;
mod line;
mod microphone;
mod playback;
mod resample;
mod speaker;

pub use microphone::CpalMicrophone;
pub use speaker::CpalSpeaker;
