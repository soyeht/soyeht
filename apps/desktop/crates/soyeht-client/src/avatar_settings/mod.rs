//! The avatar screen of a workspace on the Windows and Linux app (ADR 0166 section 3; contract 19
//! section 7): which avatar the workspace has, what the avatar thinks with, how it hears and
//! speaks, its name and its persona, and the pictures that join the library. The Mac's sheet and
//! the phone's screen are the same screen (`AvatarSettingsModel`); the words and the rules are held
//! together by the cases of `contracts/vectors/avatar-settings.json`.
//!
//! The choices are a draft. Nothing reaches the engine until Save, which gives the workspace the
//! avatar with `avatar.assign` and then renames the avatar when its name changed. A picture is
//! added to the library at once, as a step of its own: the library is global and a picture is heavy.

mod commands;
mod draft;
mod face;
mod picture;
mod rows;
mod sheet;
mod text;

pub use commands::{Assignment, Command, Event, Step};
pub use draft::Draft;
pub use face::{
    ADDRESS, ADVANCED, Action as FaceAction, FaceDraft, FaceFacts, FaceState, IMAGE_SERVICE,
    KEY_ASKED, KEY_STORED, MODEL, ModelFacts, ProviderFacts, REMOVE_KEY_BUTTON, SAVE_KEY_BUTTON,
    disclosure, key_host, size_text,
};
pub use picture::{AvatarPicture, FILE_LIMIT_BYTES, PictureFailure, face_file, initial};
pub use rows::{Choices, HearingOption, ProviderRow, VoiceChoice, VoiceOption};
pub use sheet::{Facts, Intake, Saving, Sheet, VoiceTest};
pub use text::{
    Blocker, PERSONA_SUGGESTION, STALE_VERSION, VOICE_TEST_NOT_READY, language_name, sample_line,
};

pub(crate) use commands::run;

#[cfg(test)]
mod face_tests;
#[cfg(test)]
mod save_tests;
#[cfg(test)]
mod tests;
