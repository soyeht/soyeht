//! The ONNX Runtime, loaded at run time from the library the person installed with the models
//! (`ort`'s `load-dynamic`): no build of the app needs it, and the app starts without it. The
//! library is loaded by its full path, so a runtime that the system itself ships (Windows keeps one
//! in its system folder) is never the one picked up by name. On Windows the runtime's own
//! dependencies (the Visual C++ runtime, which the wheel does not carry) are looked for only in the
//! system folder and in the runtime's own, never in the current folder or on `PATH`
//! (`soyeht_platform::library::preload`), and a computer without them says so. The loading itself is
//! `soyeht-onnx-runtime`'s, which also checks the library against its pin just before.

use ort::environment::Environment;
use soyeht_onnx_runtime::LoadError;
use soyeht_onnx_runtime::ort;
use soyeht_voice::{Help, System};
use std::path::Path;
use std::sync::Arc;

/// Why the runtime is not there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeError {
    /// The library is not at the path, or it is not a library this build can use.
    Load,
    /// The library needs a system library that this computer does not have (on Windows, the
    /// Visual C++ runtime).
    MissingDependency,
    /// The library loaded, but it would not start an environment.
    Start,
}

impl RuntimeError {
    pub fn kind(self) -> &'static str {
        match self {
            Self::Load => "runtime_load",
            Self::MissingDependency => "runtime_dependency",
            Self::Start => "runtime_start",
        }
    }
}

impl std::fmt::Display for RuntimeError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Load => {
                formatter.write_str("The ONNX Runtime is not installed, or cannot be loaded.")
            }
            Self::MissingDependency => {
                formatter.write_str(&Help::RuntimeLibrary.text(System::current()))
            }
            Self::Start => formatter.write_str("The ONNX Runtime did not start."),
        }
    }
}

impl std::error::Error for RuntimeError {}

/// The environment of the runtime installed with `store`, after its library was checked against
/// its pin immediately before the load.
pub fn installed_environment(
    store: &crate::VoiceModelStore,
) -> Result<Arc<Environment>, RuntimeError> {
    soyeht_onnx_runtime::environment(store.root()).map_err(RuntimeError::from)
}

impl From<LoadError> for RuntimeError {
    fn from(error: LoadError) -> Self {
        match error {
            LoadError::MissingDependency => Self::MissingDependency,
            LoadError::Start => Self::Start,
            LoadError::Unsupported
            | LoadError::Missing
            | LoadError::Changed
            | LoadError::Stray
            | LoadError::Refused(_) => Self::Load,
        }
    }
}

/// A session of the model file at `model`: one thread, as a model of this size needs no more and the
/// app's other work should not wait for it.
pub(crate) fn session(
    environment: &Environment,
    model: &Path,
) -> Result<ort::session::Session, ort::Error> {
    session_with_threads(environment, model, 1)
}

/// A session that may use `threads` threads for one inference.
pub(crate) fn session_with_threads(
    environment: &Environment,
    model: &Path,
    threads: usize,
) -> Result<ort::session::Session, ort::Error> {
    let mut builder = ort::session::Session::builder(environment)?.with_intra_threads(threads)?;
    builder.commit_from_file(model)
}

/// The threads a speech model of this size uses: the machine's cores but one (two at the least on a
/// machine of two), at most eight. The
/// end of a turn waits for the words and a sentence is made before it is heard, so the time of the
/// two models is what the person waits; the core left is for the window, the audio and the loop's
/// own thread, which a pool of every core would make wait for the model's. The sessions of a model
/// (Whisper's encoder and decoder) run one after the other, so their pools are not busy together;
/// a pool spins for a moment after its work, which is the cost of not waking it for every layer.
pub(crate) fn speech_threads() -> usize {
    let cores = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get);
    // One core is left, but never fewer than two threads on a machine that has two.
    cores.saturating_sub(1).max(cores.min(2)).clamp(1, 8)
}

/// The environment of the runtime that `store` holds.
pub(crate) fn environment_of(
    store: &crate::VoiceModelStore,
) -> Result<Arc<Environment>, crate::SpeechModelError> {
    installed_environment(store).map_err(speech_error)
}

/// How a runtime that is not there is told by a speech model: a library the runtime imports that is
/// missing is the person's to fix, so it keeps its own sentence (and the button that goes with it)
/// instead of the general one.
fn speech_error(error: RuntimeError) -> crate::SpeechModelError {
    match error {
        RuntimeError::MissingDependency => crate::SpeechModelError::RuntimeLibrary,
        RuntimeError::Load | RuntimeError::Start => crate::SpeechModelError::Runtime,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SpeechModelError;

    #[test]
    fn a_missing_library_of_the_runtime_is_the_speech_models_own_failure_and_the_rest_is_the_general_one()
     {
        assert_eq!(
            speech_error(RuntimeError::MissingDependency),
            SpeechModelError::RuntimeLibrary
        );
        assert_eq!(speech_error(RuntimeError::Load), SpeechModelError::Runtime);
        assert_eq!(speech_error(RuntimeError::Start), SpeechModelError::Runtime);
    }

    #[test]
    fn the_runtimes_own_sentence_for_a_missing_library_is_the_guidance() {
        assert_eq!(
            RuntimeError::MissingDependency.to_string(),
            Help::RuntimeLibrary.text(System::current())
        );
    }
}
