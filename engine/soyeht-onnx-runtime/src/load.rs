//! Loading the runtime: the pinned library, opened by its full path and handed to `ort`.

use crate::pins::held;
use ort::environment::Environment;
use soyeht_platform::library::{LibraryError, held_path, preload, preload_system};
use std::{
    path::Path,
    sync::{Arc, Mutex, PoisonError},
};

/// Why a system would not open the library, from what it said (its words name a path, so they are
/// read here and never kept).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    /// The code signature of the program forbids the library (a Mac's library validation).
    Signature,
    /// The file, or a library it needs, is not there.
    NotThere,
    /// It needs a newer system library than this system has.
    SystemTooOld,
    /// It is built for another architecture.
    Architecture,
    /// It is not the version `ort` uses.
    Version,
    /// The system gave no reason that is told apart.
    Other,
}

impl Cause {
    fn of(said: &str) -> Self {
        let said = said.to_lowercase();
        let has = |words: &[&str]| words.iter().any(|word| said.contains(word));
        if has(&[
            "code signature",
            "library load disallowed",
            "not valid for use in process",
            "different team",
        ]) {
            Self::Signature
        } else if has(&["glibc", "undefined symbol", "symbol not found", "version `"]) {
            Self::SystemTooOld
        } else if has(&[
            "no such file",
            "cannot open shared object",
            "not found",
            "cannot find the file",
        ]) {
            Self::NotThere
        } else if has(&[
            "mach-o",
            "wrong architecture",
            "elf class",
            "not a valid win32",
            "bad image",
            "invalid elf",
        ]) {
            Self::Architecture
        } else if has(&["symbol", "entry point", "api"]) {
            Self::Version
        } else {
            Self::Other
        }
    }

    fn sentence(self) -> &'static str {
        match self {
            Self::Signature => {
                "the system refused the runtime library because of this program's code signature (library validation): only a program signed with the disable-library-validation entitlement may load it"
            }
            Self::NotThere => "the runtime library, or a library it needs, is not there",
            Self::SystemTooOld => {
                "the runtime library needs a newer system library than this system has"
            }
            Self::Architecture => "the runtime library is not built for this computer",
            Self::Version => "the runtime library is not the version this program uses",
            Self::Other => "the runtime library could not be opened",
        }
    }
}

/// Why the runtime was not loaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadError {
    /// No runtime is pinned for this system.
    Unsupported,
    /// The library is not installed.
    Missing,
    /// What is installed is not the pinned file, so it is never given to the loader.
    Changed,
    /// The runtime's folder holds a file that is not part of the runtime (a stray file, or a planted
    /// one): the runtime is not loaded until it is removed, which an install does.
    Stray,
    /// The library needs a system library that this computer does not have (on Windows, the Visual
    /// C++ runtime).
    MissingDependency,
    /// The system refused to open the library.
    Refused(Cause),
    /// The library opened but would not start an environment.
    Start,
}

impl LoadError {
    pub fn kind(self) -> &'static str {
        match self {
            Self::Unsupported => "unsupported",
            Self::Missing => "missing",
            Self::Changed => "changed",
            Self::Stray => "stray",
            Self::MissingDependency => "dependency",
            Self::Refused(_) => "refused",
            Self::Start => "start",
        }
    }

    /// A fixed sentence that says it, with no path in it.
    pub fn sentence(self) -> &'static str {
        match self {
            Self::Unsupported => "no ONNX Runtime is pinned for this system",
            Self::Missing => "the ONNX Runtime is not installed",
            Self::Changed => "the installed ONNX Runtime is not the pinned file",
            Self::Stray => {
                "the ONNX Runtime's folder holds a file that is not part of it: run `soyeht avatar models install` to remove it"
            }
            Self::MissingDependency => {
                "the runtime needs a system library that this computer does not have: on Windows, the Microsoft Visual C++ Redistributable"
            }
            Self::Refused(cause) => cause.sentence(),
            Self::Start => "the runtime opened but did not start",
        }
    }
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.sentence())
    }
}

impl std::error::Error for LoadError {}

/// The one runtime of the process: `ort` loads a library once, whatever path is asked for after.
static LOADED: Mutex<Option<Arc<Environment>>> = Mutex::new(None);

/// What a library of the runtime's kind needs from the system, by soname: opened first on Linux so
/// that the loader finds them already open, and not in the library's own folder (`$ORIGIN`). They
/// are what both pinned Linux libraries name (`readelf -d`); a name that is not on a system is only
/// logged.
const SYSTEM_LIBRARIES: [&str; 7] = [
    "libdl.so.2",
    "librt.so.1",
    "libpthread.so.0",
    "libstdc++.so.6",
    "libm.so.6",
    "libgcc_s.so.1",
    "libc.so.6",
];

/// The environment of the runtime installed under `models`. The library is checked against its pin
/// once for the process, when it is first loaded: the folder must hold nothing else, and the file
/// that was read and hashed is held open until it is loaded (Windows: nobody else can write or
/// delete it; Linux: it loads through the inode that was hashed, so a swapped name is not
/// what loads, though the same person can still overwrite the file in place; a Mac has neither, and
/// the folder is the person's own). A runtime that failed to load is tried again at the next call (the person may
/// have installed it since); one that loaded stays.
pub fn environment(models: &Path) -> Result<Arc<Environment>, LoadError> {
    if let Some(loaded) = loaded() {
        return Ok(loaded);
    }
    let held = held(models)?;
    environment_at(&held_path(&held.file, &held.path))
}

fn loaded() -> Option<Arc<Environment>> {
    LOADED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// The environment of the library at `library`, which the caller has checked and holds.
fn environment_at(library: &Path) -> Result<Arc<Environment>, LoadError> {
    let mut loaded = LOADED.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(environment) = loaded.as_ref() {
        return Ok(Arc::clone(environment));
    }
    preload_system(&SYSTEM_LIBRARIES);
    // The preload keeps the library open for the rest of the process, also when the environment
    // below then fails to start: it is the same file, the next attempt finds it already open.
    preload(library).map_err(|error| {
        soyeht_platform::log::failure("onnx_runtime.preload", &error);
        match error {
            LibraryError::MissingDependency => LoadError::MissingDependency,
            LibraryError::Relative | LibraryError::Missing => LoadError::Refused(Cause::NotThere),
            LibraryError::Load => LoadError::Refused(Cause::Other),
        }
    })?;
    // The cause is in the error's debug form (the system's own words), not in its display.
    let builder = ort::init_from(library)
        .map_err(|error| LoadError::Refused(Cause::of(&format!("{error:?}"))))?;
    let environment = Arc::new(builder.build().map_err(|_| LoadError::Start)?);
    *loaded = Some(Arc::clone(&environment));
    Ok(environment)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_system_says_about_a_library_it_will_not_open_becomes_a_cause() {
        let validation = "dlopen(/x/libonnxruntime.dylib, 0x0005): code signature in <ABC> 'libonnxruntime.dylib' not valid for use in process: library load disallowed by system policy";
        assert_eq!(Cause::of(validation), Cause::Signature);
        assert_eq!(
            Cause::of(
                "/x/libonnxruntime.so: cannot open shared object file: No such file or directory"
            ),
            Cause::NotThere
        );
        assert_eq!(
            Cause::of("/lib/libstdc++.so.6: version `GLIBCXX_3.4.32' not found (required by /x)"),
            Cause::SystemTooOld
        );
        assert_eq!(
            Cause::of(
                "mach-o file, but is an incompatible architecture (have 'x86_64', need 'arm64')"
            ),
            Cause::Architecture
        );
        assert_eq!(Cause::of("something else"), Cause::Other);
        assert!(Cause::Signature.sentence().contains("library validation"));
    }

    #[test]
    fn a_runtime_that_is_not_installed_is_not_loaded() {
        let models = soyeht_platform::testing::scratch_dir("onnx-runtime-load");
        assert!(matches!(
            environment(&models),
            Err(LoadError::Missing | LoadError::Unsupported)
        ));
    }
}
