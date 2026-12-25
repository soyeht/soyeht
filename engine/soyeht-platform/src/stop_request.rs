//! The request to stop, heard without a runtime, for the process supervisor, which is to stay the
//! smallest program. ([`crate::shutdown`] is for a program that has a tokio runtime.)
//!
//! On Unix the request is a signal. On Windows nothing asks: `service stop` and `uninstall` end
//! the scheduled task (`schtasks /End`), which ends the program in the task's job without a word
//! to it, and the supervisor that runs next replaces the endpoint this one left.

use std::io;

/// Runs `action`, on a thread of its own, when the person or the system asks the process to stop
/// (interrupt or terminate). The request is listened for once this returns, and no longer ends
/// the process by itself. To be called once in a process. On Windows this does nothing and
/// returns `Ok(())`, and `action` is dropped without running.
///
/// # Errors
/// The signals could not be listened for.
pub fn on_asked(action: impl FnOnce() + Send + 'static) -> io::Result<()> {
    system::on_asked(action)
}

#[cfg(unix)]
mod system {
    use std::{
        io::{self, Read as _},
        os::{fd::IntoRawFd as _, unix::net::UnixStream},
        sync::atomic::{AtomicI32, Ordering},
    };

    /// Where the signal handler writes, once [`on_asked`] has been called.
    static WAKE: AtomicI32 = AtomicI32::new(-1);

    /// Where this thread's `errno` is.
    fn errno() -> *mut libc::c_int {
        // SAFETY: the call only returns the address of this thread's `errno`.
        #[cfg(target_os = "linux")]
        unsafe {
            libc::__errno_location()
        }
        // SAFETY: as above.
        #[cfg(target_os = "android")]
        unsafe {
            libc::__errno()
        }
        // SAFETY: as above.
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        unsafe {
            libc::__error()
        }
    }

    extern "C" fn wake(_signal: libc::c_int) {
        let byte = [0_u8];
        let errno = errno();
        // SAFETY: the address is this thread's `errno`, which the code the signal interrupted may
        // be about to read, so it is put back. `write` is async-signal-safe, reads one byte of a
        // local and leaves the descriptor, which is never closed, to fail harmlessly when it is
        // not one.
        unsafe {
            let interrupted = *errno;
            libc::write(WAKE.load(Ordering::Relaxed), byte.as_ptr().cast(), 1);
            *errno = interrupted;
        }
    }

    pub(super) fn on_asked(action: impl FnOnce() + Send + 'static) -> io::Result<()> {
        let (mut woken, waker) = UnixStream::pair()?;
        // The thread waits before a signal is taken over: one taken with nobody waiting would be
        // lost.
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
            // SAFETY: the mask is the field just zeroed, the handler only calls `write` and keeps
            // `errno`, and an exec gives a child the default handling back.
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

    #[cfg(test)]
    mod tests {
        use super::{errno, wake};

        /// With no descriptor to write to, the write fails and would leave its own `errno`.
        #[test]
        fn the_handler_leaves_the_errno_of_the_code_it_interrupts() {
            // SAFETY: this thread's `errno`, written and read on this thread.
            unsafe { *errno() = libc::EINTR };
            wake(libc::SIGTERM);
            // SAFETY: as above.
            assert_eq!(unsafe { *errno() }, libc::EINTR);
        }
    }
}

#[cfg(not(unix))]
mod system {
    use std::io;

    pub(super) fn on_asked(action: impl FnOnce() + Send + 'static) -> io::Result<()> {
        drop(action);
        Ok(())
    }
}
