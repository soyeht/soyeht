//! The rules of the voice loop, as the Windows and Linux app implements them (ADR 0166, slice 8a;
//! contract 20, `docs/contracts/20-voice-loop.md`): the turn machine, the speech text of a reply,
//! the sentence chunker, the reply feed, the part of a reply the person heard, the front end that
//! frames the microphone for the voice models, and the loop that drives them.
//!
//! The rules are pure: no recording, playing, recognising or speaking, and no clock. Time is data:
//! the stamp of each input, in milliseconds on the microphone's clock. Every number is
//! `x-clientPolicy.voice` (`soyeht_protocol::client_policy::VOICE_...`). The rules are the Apple
//! clients' too, and both pass the same vector files, `contracts/vectors/voice-turns.json`,
//! `contracts/vectors/speech-text.json` and `contracts/vectors/voice-front-end.json`. The loop
//! reaches the microphone, the speaker, the recognizer and the voice only through the traits of
//! `voice_loop`, which `soyeht-voice-audio` (cpal), `soyeht-voice-models` (ONNX) and the providers
//! of slice 8b implement.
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
mod front_end;
mod guidance;
mod heard;
mod held_back;
mod interruption;
mod machine;
mod pane;
mod reply_feed;
mod speech_text;
mod text;
mod voice_loop;

pub use chunker::SentenceChunker;
pub use config::VoiceTurnConfig;
pub use conversation::{
    Conversation, Look, LoopOutput, SessionConfig, SessionFactory, StageVoice, Step, VoiceSession,
    Wake,
};
pub use front_end::{
    EndOfTurn, EnergyVoiceActivity, FRAME_SAMPLES, Frame, FrontEnd, ModelError, Processed,
    SAMPLE_RATE, SilenceEndOfTurn, TURN_WINDOW_SAMPLES, VoiceActivity, checked_probability,
    pad_turn_window, rms, speech_level,
};
pub use guidance::{
    Remedy, System, microphone_denied, missing_runtime_library, no_microphone, remedy_for,
};
pub use heard::{WordTiming, heard_text};
pub use machine::{
    VoiceTurnAction, VoiceTurnInput, VoiceTurnMachine, VoiceTurnPhase, VoiceTurnState,
};
pub use pane::{Face, Mode, PaneReply, ReplyDiff, SpeechGate, caption, face, mode, prompt_for};
pub use reply_feed::{ReplyFeed, ReplyUpdate};
pub use speech_text::speakable;
pub use voice_loop::{
    AudioError, Authorization, CancelToken, LoopSession, LoopStatus, MicSink, Microphone,
    PlaybackDone, RecognitionSink, RefusedSession, Speaker, SpeechError, SpeechEvent,
    SpeechRecognizer, SpeechRecognizing, SpeechSession, SpeechSynthesizing, SynthesizedSpeech,
    VoiceHooks, VoiceLoop, VoiceLoopError, VoiceLoopOptions, VoicePorts, VoiceTurn,
};
