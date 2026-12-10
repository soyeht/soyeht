//! This process's standard streams, as the program that carries bytes between them and a socket
//! needs them.

use std::{fs::File, io};

/// Standard output with no buffer of its own: a write goes to the descriptor in one call. The
/// standard library's `Stdout` is line-buffered, and so splits a write that holds a line feed in
/// two. The returned file is a duplicate of the descriptor, so dropping it does not close it.
///
/// # Errors
/// The system's, when standard output is closed or cannot be duplicated.
pub fn unbuffered_output() -> io::Result<File> {
    let stdout = io::stdout();
    #[cfg(unix)]
    let owned = std::os::fd::AsFd::as_fd(&stdout).try_clone_to_owned()?;
    #[cfg(windows)]
    let owned = std::os::windows::io::AsHandle::as_handle(&stdout).try_clone_to_owned()?;
    Ok(File::from(owned))
}
