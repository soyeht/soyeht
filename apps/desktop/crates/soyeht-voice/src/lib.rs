//! The pure rules of the voice loop, as the Windows and Linux app implements them (ADR 0166,
//! slice 8a; contract 20, `docs/contracts/20-voice-loop.md`): the turn machine, the speech text of
//! a reply, the sentence chunker, the reply feed and the part of a reply the person heard.
//!
//! Nothing here records, plays, recognises, speaks or keeps a clock. Time is data: the stamp of
//! each input, in milliseconds on the microphone's clock. Every number is `x-clientPolicy.voice`
//! (`soyeht_protocol::client_policy::VOICE_...`). The rules are the Apple clients' too, and both
//! pass the same vector files, `contracts/vectors/voice-turns.json` and
//! `contracts/vectors/speech-text.json`.
//!
//! The avatar pane's rules (`pane`: the face, the line to the agent, the replies of a transcript, which
//! of them are spoken; vectors `contracts/vectors/avatar-pane.json`) and the conversation that wires
//! them to a voice loop through the `VoiceSession` seam (`conversation`) live here too: a pane works with
//! no loop, and the loop of the app plugs in without a change to either.
//!
//! The speech text reads what the shared Markdown parser of `soyeht-client` (ADR 0087) gives, so
//! this crate sits with the desktop client and not with the engine's building blocks.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

mod chunker;
mod config;
mod conversation;
mod heard;
mod held_back;
mod interruption;
mod machine;
mod pane;
mod reply_feed;
mod speech_text;
mod text;

pub use chunker::SentenceChunker;
pub use config::VoiceTurnConfig;
pub use conversation::{
    Conversation, Look, LoopOutput, SessionConfig, SessionFactory, StageVoice, Step, VoiceSession,
    Wake,
};
pub use heard::{WordTiming, heard_text};
pub use machine::{VoiceTurnAction, VoiceTurnInput, VoiceTurnMachine, VoiceTurnPhase};
pub use pane::{Face, Mode, PaneReply, ReplyDiff, SpeechGate, caption, face, mode, prompt_for};
pub use reply_feed::{ReplyFeed, ReplyUpdate};
pub use speech_text::speakable;
