//! The request to stop, heard without a runtime, for the process supervisor, which is to stay the
//! smallest program. ([`crate::shutdown`] is for a program that has a tokio runtime.) Unix only:
//! Windows ends a task without asking the program.

use std::{
    io::{self, Read as _},
    os::{fd::IntoRawFd as _, unix::net::UnixStream},
    sync::atomic::{AtomicI32, Ordering},
};

/// Where the signal handler writes, once [`on_asked`] has been called.
static WAKE: AtomicI32 = AtomicI32::new(-1);

extern "C" fn wake(_signal: libc::c_int) {
    let byte = [0_u8];
    // SAFETY: `write` is async-signal-safe, reads one byte of a local and leaves the descriptor,
    // which is never closed, to fail harmlessly when it is not one.
    unsafe { libc::write(WAKE.load(Ordering::Relaxed), byte.as_ptr().cast(), 1) };
}

/// Runs `action`, on a thread of its own, when the person or the system asks the process to stop
/// (interrupt or terminate). The request is listened for once this returns, and no longer ends
/// the process by itself. To be called once in a process.
///
/// # Errors
/// The signals could not be listened for.
pub fn on_asked(action: impl FnOnce() + Send + 'static) -> io::Result<()> {
    let (mut woken, waker) = UnixStream::pair()?;
    // The thread waits before a signal is taken over: one taken with nobody waiting would be lost.
    std::thread::Builder::new()
        .name("stop-request".to_owned())
        .spawn(move || match woken.read_exact(&mut [0]) {
            Ok(()) => action(),
            Err(error) => crate::log::failure("process.stop_request_lost", &error),
        })?;
    WAKE.store(waker.into_raw_fd(), Ordering::Relaxed);
    for signal in [libc::SIGINT, libc::SIGTERM] {
        // SAFETY: an all-zero `sigaction` is a valid one with no flags and no handler yet.
        let mut taken: libc::sigaction = unsafe { std::mem::zeroed() };
        taken.sa_sigaction = wake as extern "C" fn(libc::c_int) as libc::sighandler_t;
        taken.sa_flags = libc::SA_RESTART;
        // SAFETY: the mask is the field just zeroed, the handler only calls `write`, and an
        // exec gives a child the default handling back.
        let done = unsafe {
            libc::sigemptyset(&raw mut taken.sa_mask);
            libc::sigaction(signal, &raw const taken, std::ptr::null_mut())
        };
        if done != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}
