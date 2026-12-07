//! Loading a shared library by its full path before a program that loads it by name could be
//! fooled (ADR 0166, slice 9b). On Windows the DLL is opened with a search that takes only the
//! system folder and the library's own folder: never the current folder or the `PATH` a program of
//! the person's could have written to. Elsewhere the loader of `ort` (`dlopen` on a full path) is
//! already that, so this does nothing.

use std::path::Path;

/// Why the library did not load.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadError {
    /// The file is not there.
    Missing,
    /// The file is there but a library it needs is not: on Windows, the Visual C++ runtime.
    Dependency,
    /// The system refused the file.
    Refused,
}

/// Opens the library at `path` (and keeps it open) so that a later load of the same path finds it.
#[cfg(windows)]
pub fn preload(path: &Path) -> Result<(), LoadError> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::{
        Foundation::{
            ERROR_FILE_NOT_FOUND, ERROR_MOD_NOT_FOUND, ERROR_PATH_NOT_FOUND, GetLastError,
        },
        System::LibraryLoader::{
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
        },
    };
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: `wide` is a NUL-terminated UTF-16 string that lives through the call, the file handle
    // argument must be null, and the flags are the two this function documents.
    let module = unsafe {
        LoadLibraryExW(
            wide.as_ptr(),
            std::ptr::null_mut(),
            LOAD_LIBRARY_SEARCH_SYSTEM32 | LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR,
        )
    };
    if !module.is_null() {
        return Ok(());
    }
    // SAFETY: reads the calling thread's last error, with no argument.
    Err(match unsafe { GetLastError() } {
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => LoadError::Missing,
        // The file was found (the loader says "module not found" for what it needs).
        ERROR_MOD_NOT_FOUND => LoadError::Dependency,
        _ => LoadError::Refused,
    })
}

#[cfg(not(windows))]
pub fn preload(path: &Path) -> Result<(), LoadError> {
    if path.is_file() {
        Ok(())
    } else {
        Err(LoadError::Missing)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_library_that_is_not_there_is_missing() {
        let path = std::env::temp_dir().join("soyeht-no-such-library-1234.dll");
        assert_eq!(preload(&path), Err(LoadError::Missing));
    }
}
