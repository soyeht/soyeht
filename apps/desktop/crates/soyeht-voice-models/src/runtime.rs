//! The ONNX Runtime, loaded at run time from the library the person installed with the models
//! (`ort`'s `load-dynamic`): no build of the app needs it, and the app starts without it. The
//! library is loaded by its full path, so a runtime that the system itself ships (Windows keeps one
//! in its system folder) is never the one picked up by name.

use ort::environment::Environment;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

/// Why the runtime is not there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeError {
    /// The library is not at the path, or it is not a library this build can use.
    Load,
    /// The library loaded, but it would not start an environment.
    Start,
}

impl RuntimeError {
    pub fn kind(self) -> &'static str {
        match self {
            Self::Load => "runtime_load",
            Self::Start => "runtime_start",
        }
    }
}

impl std::fmt::Display for RuntimeError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Load => "The ONNX Runtime is not installed, or cannot be loaded.",
            Self::Start => "The ONNX Runtime did not start.",
        })
    }
}

impl std::error::Error for RuntimeError {}

/// The one runtime of the process: `ort` loads a library once, whatever path is asked for after.
static LOADED: Mutex<Option<(PathBuf, Arc<Environment>)>> = Mutex::new(None);

/// The environment of the runtime at `library`. A runtime that failed to load is tried again at the
/// next call (the person may have installed it since); one that loaded stays.
pub fn environment(library: &Path) -> Result<Arc<Environment>, RuntimeError> {
    let mut loaded = LOADED.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, environment)) = loaded.as_ref() {
        return Ok(environment.clone());
    }
    let builder = ort::init_from(library).map_err(|_| RuntimeError::Load)?;
    let environment = Arc::new(builder.build().map_err(|_| RuntimeError::Start)?);
    *loaded = Some((library.to_path_buf(), environment.clone()));
    Ok(environment)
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

/// The threads a speech model of this size uses: all the machine's, at most eight. The two models
/// run while the loop waits for them (the end of a turn waits for the words, a sentence is made
/// before it is heard), and the time of the recognizer is what the person waits.
pub(crate) fn speech_threads() -> usize {
    std::thread::available_parallelism()
        .map_or(1, std::num::NonZeroUsize::get)
        .clamp(1, 8)
}

/// The environment of the runtime library at `library`, whose failure is the speech models' own.
pub(crate) fn environment_at(library: &Path) -> Result<Arc<Environment>, crate::SpeechModelError> {
    environment(library).map_err(|_| crate::SpeechModelError::Runtime)
}

/// The environment of the runtime that `store` holds.
pub(crate) fn environment_of(
    store: &crate::VoiceModelStore,
) -> Result<Arc<Environment>, crate::SpeechModelError> {
    let library = store
        .runtime_library()
        .ok_or(crate::SpeechModelError::Runtime)?;
    environment_at(&library)
}
