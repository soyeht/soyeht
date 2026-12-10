//! Opening a library that the app installed itself, by its full path.
//!
//! The ONNX Runtime of the voice loop is such a library. On Windows the loader finds the libraries
//! that a library needs in the folders of the process (the current folder, `PATH`), which a program
//! of the same person could plant a file in, unless it is told to look only in the system folder
//! (the library's own folder is not searched either: a file planted beside it would run). [`preload`]
//! opens the library that way and keeps it open, so that the
//! opening by name that a loader crate does next finds it already there. A library that needs
//! something this computer does not have is told apart from one that is missing, so the person can
//! be told what to install. Elsewhere there is nothing to plant, and it only checks that the file is
//! there: the same public shape on every system.
//!
//! A library that is checked and then opened must be opened as the file that was checked, and must
//! find what it needs only where the system keeps it, not beside itself: [`held_path`] names the
//! open file that was read (on Linux through `/proc/self/fd`, so the inode that was hashed is what loads
//! and a name swapped after the check is not, though the same person can overwrite the file in place, and `$ORIGIN` is not the folder of the library), [`preload_system`] opens the
//! system libraries a Linux library names as its needs before it, so its `$ORIGIN` run path is never
//! searched for them, and on Windows only the system folder is searched for what a library imports.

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

/// The path to open for a library whose bytes were read from `file` (a handle of
/// `soyeht_platform::fs::read_regular_held_under`): on Linux the open file's own entry, so the file
/// that is loaded is the one that was read; elsewhere `path`, which the handle protects while it is
/// held (Windows) or which the caller's folder check covers (macOS).
pub fn held_path(file: &std::fs::File, path: &Path) -> std::path::PathBuf {
    system::held_path(file, path)
}

/// Opens the system libraries named by their sonames (`libstdc++.so.6`) before a library that needs
/// them, so the loader finds them already open and does not search the library's own folder for
/// them. A name that will not open is logged and left to the loader. Only Linux has this to do.
pub fn preload_system(names: &[&str]) {
    system::preload_system(names);
}

#[cfg(windows)]
mod system {
    use super::LibraryError;
    use std::{ffi::OsStr, os::windows::ffi::OsStrExt, path::Path, ptr};
    use windows_sys::Win32::Foundation::{ERROR_MOD_NOT_FOUND, ERROR_PROC_NOT_FOUND, GetLastError};
    use windows_sys::Win32::System::Diagnostics::Debug::{
        GetThreadErrorMode, SEM_FAILCRITICALERRORS, SetThreadErrorMode,
    };
    use windows_sys::Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};

    pub(super) fn held_path(_file: &std::fs::File, path: &Path) -> std::path::PathBuf {
        path.to_path_buf()
    }

    pub(super) fn preload_system(_names: &[&str]) {}

    pub(super) fn preload(path: &Path) -> Result<(), LibraryError> {
        let wide: Vec<u16> = OsStr::new(path).encode_wide().chain(Some(0)).collect();
        // A file that is not a library would otherwise raise the system's "Bad Image" box and wait
        // for a click that nobody sees on the loop's thread: the failure is only returned.
        // SAFETY: reads the error mode of the calling thread.
        let before = unsafe { GetThreadErrorMode() };
        // SAFETY: sets the error mode of the calling thread (what it had, and this); the previous
        // mode is known from the read above.
        let changed =
            unsafe { SetThreadErrorMode(before | SEM_FAILCRITICALERRORS, ptr::null_mut()) } != 0;
        // SAFETY: `wide` is a NUL-terminated UTF-16 path that outlives the call, the file handle
        // must be null, and the flag is a documented search flag: what the library imports is
        // looked for in the system folder only, never in the library's own folder (a stranger's
        // file there would run in this process). The module is never freed: the loader's
        // reference is what keeps it open.
        let module =
            unsafe { LoadLibraryExW(wide.as_ptr(), ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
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
    use std::path::{Path, PathBuf};

    pub(super) fn preload(_path: &Path) -> Result<(), LibraryError> {
        Ok(())
    }

    #[cfg(target_os = "linux")]
    pub(super) fn held_path(file: &std::fs::File, _path: &Path) -> PathBuf {
        use std::os::fd::AsRawFd as _;
        PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()))
    }

    #[cfg(not(target_os = "linux"))]
    pub(super) fn held_path(_file: &std::fs::File, path: &Path) -> PathBuf {
        path.to_path_buf()
    }

    #[cfg(target_os = "linux")]
    pub(super) fn preload_system(names: &[&str]) {
        for name in names {
            let Ok(c_name) = std::ffi::CString::new(*name) else {
                continue;
            };
            // SAFETY: `c_name` is a NUL-terminated string that outlives the call. The handle is
            // never closed: a system library stays open for the rest of the process, which is what
            // makes the loader match it by name later.
            let handle =
                unsafe { libc::dlopen(c_name.as_ptr(), libc::RTLD_NOW | libc::RTLD_GLOBAL) };
            if handle.is_null() {
                crate::log::event("platform.system_library_not_opened", &[("name", name)]);
            }
        }
    }

    #[cfg(not(target_os = "linux"))]
    pub(super) fn preload_system(_names: &[&str]) {}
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
