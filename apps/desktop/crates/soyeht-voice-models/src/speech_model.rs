//! What Whisper and Kokoro have in common as files on disk and sessions of the runtime: they load from
//! the folder of a `VoiceModelStore`, on the runtime that store holds or on a library named by the
//! caller (a system the app does not run on, such as the Mac this is developed on).

use crate::install::VoiceModelStore;
use crate::runtime::{environment_at, environment_of};
use crate::speech_error::SpeechModelError;
use ort::environment::Environment;
use std::path::Path;

pub trait SpeechModel: Sized {
    /// Loads the model of `store` into `environment`. The model must be installed.
    fn load(environment: &Environment, store: &VoiceModelStore) -> Result<Self, SpeechModelError>;

    /// Loads the model that `store` holds, on the runtime it holds.
    fn load_installed(store: &VoiceModelStore) -> Result<Self, SpeechModelError> {
        let environment = environment_of(store)?;
        Self::load(&environment, store)
    }

    /// Loads the model that `store` holds, on the runtime library at `library`.
    fn load_from_library(
        library: &Path,
        store: &VoiceModelStore,
    ) -> Result<Self, SpeechModelError> {
        let environment = environment_at(library)?;
        Self::load(&environment, store)
    }
}
