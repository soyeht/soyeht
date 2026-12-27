//! How a connection is ended from another thread than the one that uses it.

use std::net::{Shutdown, TcpStream};
#[cfg(unix)]
use std::os::unix::net::UnixStream;

/// A connection any thread may end.
pub trait End {
    /// Ends the connection in both directions, and frees a thread that waits in a read or a write
    /// of it. The peer may have closed it already; either way it ends here, so a failure is no
    /// news.
    fn end(&self);
}

macro_rules! end {
    ($stream:ty) => {
        impl End for $stream {
            fn end(&self) {
                // One side at a time: macOS refuses to shut both once the peer has ended its own
                // side, and a write in progress would go on.
                for side in [Shutdown::Write, Shutdown::Read] {
                    // ignored: the peer may have closed it already.
                    let _ = self.shutdown(side);
                }
                #[cfg(windows)]
                cancel(self);
            }
        }
    };
}

end!(TcpStream);
#[cfg(unix)]
end!(UnixStream);

/// A read or a write that waits goes on after a shutdown on Windows, until the peer is gone (seen
/// on Windows 11): what is under way on the socket is cancelled.
#[cfg(windows)]
fn cancel(stream: &TcpStream) {
    use std::os::windows::io::AsRawSocket as _;
    use windows_sys::Win32::System::IO::CancelIoEx;
    // SAFETY: the socket is open for as long as `stream` is borrowed, and no operation is named,
    // so no pointer is read.
    // ignored: with nothing under way there is nothing to cancel.
    let _ = unsafe { CancelIoEx(stream.as_raw_socket() as _, std::ptr::null()) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{Read as _, Write as _},
        sync::mpsc,
        time::Duration,
    };

    #[test]
    fn a_read_that_waits_for_a_silent_peer_ends_with_the_connection() {
        let (stream, _silent) = crate::local::pair().unwrap();
        let mut reader = stream.try_clone().unwrap();
        let (ended, end) = mpsc::channel();
        let reading = std::thread::spawn(move || {
            let read = reader.read(&mut [0; 1]);
            ended.send(matches!(read, Ok(0) | Err(_))).unwrap();
        });
        let waits = end.recv_timeout(Duration::from_millis(200));
        assert_eq!(waits, Err(mpsc::RecvTimeoutError::Timeout));
        stream.end();
        assert_eq!(end.recv_timeout(Duration::from_secs(20)), Ok(true));
        reading.join().unwrap();
    }

    #[test]
    fn a_write_that_waits_for_a_peer_that_reads_nothing_ends_with_the_connection() {
        let (stream, _silent) = crate::local::pair().unwrap();
        let mut writer = stream.try_clone().unwrap();
        let (moved, progress) = mpsc::channel();
        let writing = std::thread::spawn(move || {
            while writer.write(&[0; 16 * 1024]).is_ok() {
                moved.send(()).unwrap();
            }
        });
        // Nothing moves any more: the write waits.
        while progress.recv_timeout(Duration::from_millis(200)).is_ok() {}
        assert!(!writing.is_finished());
        stream.end();
        // A write that ended just before may still be told.
        let ended = std::iter::repeat_with(|| progress.recv_timeout(Duration::from_secs(20)))
            .find_map(Result::err);
        assert_eq!(ended, Some(mpsc::RecvTimeoutError::Disconnected));
        writing.join().unwrap();
    }
}
