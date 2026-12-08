//! Opening a library that the app installed itself, by its full path.
//!
//! The ONNX Runtime of the voice loop is such a library. On Windows the loader finds the libraries
//! that a library needs in the folders of the process (the current folder, `PATH`), which a program
//! of the same person could plant a file in, unless it is told to look only in the system folder and
//! in the library's own. [`preload`] opens the library that way and keeps it open, so that the
//! opening by name that a loader crate does next finds it already there. A library that needs
//! something this computer does not have is told apart from one that is missing, so the person can
//! be told what to install. Elsewhere there is nothing to plant, and it only checks that the file is
//! there: the same public shape on every system.

use std::path::Path;

/// Why a library was not opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibraryError {
    /// The path is not absolute, so what it names depends on the folder the program runs in.
    Relative,
    /// There is no file at the path.
    Missing,
    /// The library is there, but a library it needs is not on this computer (on Windows, the
    /// Visual C++ runtime).
    MissingDependency,
    /// The file is not a library this program can open.
    Load,
}

impl crate::log::Failure for LibraryError {
    fn failure_kind(&self) -> String {
        match self {
            Self::Relative => "relative",
            Self::Missing => "missing",
            Self::MissingDependency => "missing_dependency",
            Self::Load => "load",
        }
        .to_owned()
    }
}

impl std::fmt::Display for LibraryError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Relative => "The library's path is not absolute.",
            Self::Missing => "The library is not there.",
            Self::MissingDependency => "A library that this library needs is not on this computer.",
            Self::Load => "The library cannot be opened.",
        })
    }
}

impl std::error::Error for LibraryError {}

/// Opens the library at `path` (an absolute path), looking for what it needs only in the system
/// folder and in its own, and keeps it open for the rest of the process.
pub fn preload(path: &Path) -> Result<(), LibraryError> {
    if !path.is_absolute() {
        return Err(LibraryError::Relative);
    }
    if !path.is_file() {
        return Err(LibraryError::Missing);
    }
    system::preload(path)
}

#[cfg(windows)]
mod system {
    use super::LibraryError;
    use std::{ffi::OsStr, os::windows::ffi::OsStrExt, path::Path, ptr};
    use windows_sys::Win32::Foundation::{ERROR_MOD_NOT_FOUND, ERROR_PROC_NOT_FOUND, GetLastError};
    use windows_sys::Win32::System::Diagnostics::Debug::{
        GetThreadErrorMode, SEM_FAILCRITICALERRORS, SetThreadErrorMode,
    };
    use windows_sys::Win32::System::LibraryLoader::{
        LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
    };

    pub(super) fn preload(path: &Path) -> Result<(), LibraryError> {
        let wide: Vec<u16> = OsStr::new(path).encode_wide().chain(Some(0)).collect();
        // A file that is not a library would otherwise raise the system's "Bad Image" box and wait
        // for a click that nobody sees on the loop's thread: the failure is only returned.
        // SAFETY: reads the error mode of the calling thread.
        let before = unsafe { GetThreadErrorMode() };
        let mut previous = 0;
        // SAFETY: sets the error mode of the calling thread (what it had, and this), and `previous`
        // outlives the call.
        let changed =
            unsafe { SetThreadErrorMode(before | SEM_FAILCRITICALERRORS, &mut previous) } != 0;
        // SAFETY: `wide` is a NUL-terminated UTF-16 path that outlives the call, the file handle
        // must be null, and the flags are two of the documented search flags that go together. The
        // module is never freed: the loader's reference is what keeps it open.
        let module = unsafe {
            LoadLibraryExW(
                wide.as_ptr(),
                ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_SYSTEM32 | LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR,
            )
        };
        // SAFETY: reads the calling thread's last error, before anything else can change it.
        let error = unsafe { GetLastError() };
        if changed {
            // SAFETY: puts the thread's error mode back; no previous mode is wanted in return.
            unsafe { SetThreadErrorMode(before, ptr::null_mut()) };
        }
        if !module.is_null() {
            return Ok(());
        }
        match error {
            ERROR_MOD_NOT_FOUND | ERROR_PROC_NOT_FOUND => Err(LibraryError::MissingDependency),
            _ => Err(LibraryError::Load),
        }
    }
}

#[cfg(not(windows))]
mod system {
    use super::LibraryError;
    use std::path::Path;

    pub(super) fn preload(_path: &Path) -> Result<(), LibraryError> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_with_no_file_is_a_missing_library_and_a_relative_one_is_refused() {
        let path = std::env::temp_dir().join("soyeht-no-such-library");
        assert_eq!(preload(&path), Err(LibraryError::Missing));
        assert_eq!(
            preload(Path::new("onnxruntime.dll")),
            Err(LibraryError::Relative)
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_file_that_is_not_a_library_does_not_open() {
        let path =
            std::env::temp_dir().join(format!("soyeht-not-a-library-{}.dll", std::process::id()));
        std::fs::write(&path, b"not a library").unwrap();
        assert_eq!(preload(&path), Err(LibraryError::Load));
        std::fs::remove_file(&path).unwrap();
    }
}
