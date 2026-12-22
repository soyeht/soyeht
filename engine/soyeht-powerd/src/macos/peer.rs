//! Who is on the other end of a connection: its user, and its code.

use super::{
    cf::{Object, Owned, text_of},
    signature,
};
use crate::{
    admission::{CachedConsole, is_console_user},
    server::Admit,
};
use std::{
    ffi::c_void,
    io,
    mem::size_of,
    os::{fd::AsRawFd, unix::net::UnixStream},
    sync::Mutex,
    time::{Duration, Instant},
};

#[link(name = "SystemConfiguration", kind = "framework")]
unsafe extern "C" {
    fn SCDynamicStoreCopyConsoleUser(
        store: Object,
        uid: *mut libc::uid_t,
        gid: *mut libc::gid_t,
    ) -> Object;
}

/// The user of the process at the other end, from the credentials the kernel took when it
/// connected (`LOCAL_PEERCRED`): nothing the peer says.
fn peer_uid(stream: &UnixStream) -> io::Result<u32> {
    // SAFETY: all zeroes is a valid `xucred` (integers and an array of them).
    let mut credentials: libc::xucred = unsafe { std::mem::zeroed() };
    let mut length = size_of::<libc::xucred>() as libc::socklen_t;
    // SAFETY: the descriptor is a live socket, and the buffer is `xucred`-sized as `length` says.
    let status = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_LOCAL,
            libc::LOCAL_PEERCRED,
            (&raw mut credentials).cast::<c_void>(),
            &raw mut length,
        )
    };
    if status != 0 {
        return Err(io::Error::last_os_error());
    }
    if credentials.cr_version != 0 {
        return Err(io::Error::other("unknown credentials version"));
    }
    Ok(credentials.cr_uid)
}

/// The audit token of the process at the other end (`LOCAL_PEERTOKEN`): the identity the code
/// signature is checked against, which unlike a process id cannot be reused by another process.
pub fn peer_token(stream: &UnixStream) -> io::Result<[u32; 8]> {
    let mut token = [0u32; 8];
    let mut length = size_of::<[u32; 8]>() as libc::socklen_t;
    // SAFETY: the descriptor is a live socket, and the buffer is 32 bytes as `length` says.
    let status = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_LOCAL,
            libc::LOCAL_PEERTOKEN,
            token.as_mut_ptr().cast::<c_void>(),
            &raw mut length,
        )
    };
    if status == 0 {
        Ok(token)
    } else {
        Err(io::Error::last_os_error())
    }
}

/// The user at the computer's screen, or none at the login window.
fn console_uid() -> Option<u32> {
    let mut uid: libc::uid_t = 0;
    let mut gid: libc::gid_t = 0;
    // SAFETY: a null store asks for a temporary one; the two places are for one id each.
    let name = Owned::new(unsafe {
        SCDynamicStoreCopyConsoleUser(std::ptr::null(), &raw mut uid, &raw mut gid)
    })?;
    // At the login window the "user" is `loginwindow`, whose id is root's.
    text_of(name.0)
        .filter(|name| name != "loginwindow")
        .map(|_| uid)
}

/// What is asked of the peer's code.
pub enum CodeCheck {
    /// The helper is unsigned (a development build): only the user is checked.
    Skipped,
    /// The peer's code must meet the requirement.
    Requirement(signature::Requirement),
    /// The helper is signed but the requirement could not be made: no peer is let in.
    RefuseAll,
}

/// The console user's programs, and when the helper is signed, only the engine's.
pub struct Console {
    code: CodeCheck,
    console: Mutex<CachedConsole>,
}

/// How long the console user is remembered: a person switching users waits no longer than this
/// for a connection, and a flood of connections costs one lookup a second.
const CONSOLE_TTL: Duration = Duration::from_secs(1);

impl Console {
    pub fn new(code: CodeCheck) -> Self {
        Self {
            code,
            console: Mutex::new(CachedConsole::new(CONSOLE_TTL)),
        }
    }
}

impl Admit for Console {
    fn admit_user(&self, stream: &UnixStream) -> bool {
        let Ok(uid) = peer_uid(stream) else {
            return false;
        };
        let console = self
            .console
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(Instant::now(), console_uid);
        is_console_user(uid, console)
    }

    fn admit_code(&self, stream: &UnixStream) -> bool {
        match &self.code {
            CodeCheck::Skipped => true,
            CodeCheck::RefuseAll => false,
            CodeCheck::Requirement(requirement) => peer_token(stream)
                .map(|token| requirement.met_by(&token))
                .unwrap_or(false),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_peer_of_a_connection_to_this_process_is_this_user() {
        let (one, two) = UnixStream::pair().unwrap();
        // SAFETY: `getuid` takes nothing and cannot fail.
        let me = unsafe { libc::getuid() };
        assert_eq!(peer_uid(&one).unwrap(), me);
        assert_eq!(peer_uid(&two).unwrap(), me);
        assert!(peer_token(&one).is_ok());
    }

    #[test]
    fn the_console_user_can_be_looked_up() {
        // Nobody may be at the console (a test host with no session): the lookup still answers.
        let _ = console_uid();
    }
}

#[cfg(test)]
mod code_tests {
    use super::*;

    #[test]
    fn a_signed_helper_that_cannot_make_its_requirement_lets_nobody_in() {
        let (one, _two) = UnixStream::pair().unwrap();
        assert!(!Console::new(CodeCheck::RefuseAll).admit_code(&one));
        assert!(Console::new(CodeCheck::Skipped).admit_code(&one));
    }
}
