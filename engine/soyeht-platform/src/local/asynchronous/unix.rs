use crate::local::BindError;
use std::{io, path::Path};
use tokio::net::{UnixListener, UnixStream};

pub use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};

pub type Stream = UnixStream;

/// A listening Unix socket, owner-only.
pub struct Listener(UnixListener);

impl Listener {
    /// Replaces a stale socket at `path` and listens there. Only the owner may connect.
    pub fn bind(path: &Path) -> Result<Self, BindError> {
        let std_listener = crate::local::Listener::bind(path)?.into_std();
        std_listener.set_nonblocking(true)?;
        Ok(Self(UnixListener::from_std(std_listener)?))
    }

    /// Waits for the next connection.
    pub async fn accept(&mut self) -> io::Result<Stream> {
        self.0.accept().await.map(|(stream, _)| stream)
    }
}

/// Whether the peer of `stream` runs as the same user as this process; a peer the kernel cannot
/// name is not.
pub fn same_user(stream: &Stream) -> bool {
    use std::os::fd::AsRawFd;
    crate::local::unix::descriptor_peer_is_same_user(stream.as_raw_fd()).is_ok_and(|same| same)
}

/// The process that opened the other end of `stream`, as the kernel noted it when it connected. It
/// may have ended since, and its number may name another one.
///
/// # Errors
/// The system's error when it names no process, and `Unsupported` on a system whose local endpoint
/// names none.
pub fn peer_process(stream: &Stream) -> io::Result<u32> {
    use std::os::fd::AsRawFd;
    crate::local::unix::peer_process_of(stream.as_raw_fd())
}

/// Two connected streams, for tests and in-process wiring.
pub fn pair() -> io::Result<(Stream, Stream)> {
    UnixStream::pair()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_peer_of_an_asynchronous_socket_pair_is_this_user() {
        let (left, _right) = pair().unwrap();
        assert!(same_user(&left));
        assert_eq!(peer_process(&left).unwrap(), std::process::id());
        // A descriptor that is no socket is not a peer without a name: the lookup itself failed.
        assert!(crate::local::unix::peer_process_of(-1).is_err());
    }
}
