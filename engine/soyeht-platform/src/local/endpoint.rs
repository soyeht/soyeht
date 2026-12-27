//! The proofs a client and a listener exchange before either trusts the other, and the endpoint
//! file of the loopback flavour of the local endpoint.
//!
//! One exchange serves both flavours (ADR 0160). The loopback endpoint of Windows keeps its
//! secret in the endpoint file; a Unix socket that asks for the proof keeps it in an owner-only
//! file beside the socket ([`write_secret`], [`read_secret`]). The bytes on the wire are the same,
//! and so is the code that sends and checks them ([`serve`], [`prove`]).
//!
//! The secret never crosses the connection. The client sends a random nonce; the listener
//! answers with its own nonce and an HMAC of both nonces under the secret, which only a process
//! that read the owner-only file can compute; the client checks it and answers with the HMAC for
//! the other direction. A process that merely listens on the port (a leftover of a dead engine,
//! or a squatter) cannot answer, so the client stops after sending its nonce.
//!
//! A live listener holds the lock of its endpoint file (an exclusive lock on one byte far past
//! the end, so the file stays readable), and the system drops the lock when the process ends,
//! however it ends: a crash, a kill or a reboot leave the file but not the lock. A client that
//! can take the lock knows nothing listens and says so at once. Asking the network is not
//! enough: Windows reports a refused loopback connection only after about two seconds, as long
//! as a client can afford to wait, so an engine that is absent looks the same as one that is
//! slow.

use crate::fs::OpenOptionsPrivateExt as _;
use hmac::{Hmac, Mac};
use sha2::Sha256;
#[cfg(unix)]
use std::os::unix::net::UnixStream;
use std::{
    collections::VecDeque,
    fs::{File, OpenOptions},
    io,
    io::{Read, Write},
    net::TcpStream,
    path::Path,
    time::{Duration, Instant},
};
#[cfg(any(windows, test))]
use {
    super::BindError,
    std::{
        fs,
        net::{Ipv4Addr, SocketAddr, SocketAddrV4},
    },
};

pub(super) const TOKEN_BYTES: usize = 32;
pub(super) const NONCE_BYTES: usize = 32;
pub(super) const PROOF_BYTES: usize = 32;
/// How long a connection has, in all, to finish the exchange before it is dropped, however its
/// bytes arrive.
pub(super) const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(2);
/// Connections that may be mid-exchange at once. At the limit the oldest one is dropped to make
/// room, so a connection that never answers cannot keep a good client out.
///
/// A connection that fails, or runs out of time, counts until it is closed. One that is dropped to
/// make room stops counting at once, when it is shut down; its thread and its descriptor last
/// until its read returns. That is at once on Unix. On Windows it was not verified, and the read
/// ends at [`HANDSHAKE_TIMEOUT`] at the latest: the threads and descriptors are then at most these
/// and one for each connection dropped in the last two seconds.
pub(super) const MAX_PENDING: usize = 256;
const MAGIC: &str = "soyeht-local-2";
/// The second word of the secret file of a Unix socket (an endpoint file has a port there).
#[cfg(unix)]
const SECRET: &str = "secret";

/// The size of a secret file: the magic, `secret`, the 64 digits and the newline, with a space
/// between the words.
#[cfg(unix)]
const SECRET_FILE_BYTES: u64 = (MAGIC.len() + 1 + SECRET.len() + 1 + TOKEN_BYTES * 2 + 1) as u64;
/// What a reader tolerates past the expected file size (a trailing blank or two), before it
/// refuses the file.
const SECRET_FILE_SLACK: u64 = 8;
/// The largest valid endpoint file: the magic, a 5-digit port, the 64 digits, a newline and slack.
#[cfg(any(windows, test))]
const ENDPOINT_FILE_MAX_BYTES: u64 =
    (MAGIC.len() + 1 + 5 + 1 + TOKEN_BYTES * 2 + 1) as u64 + SECRET_FILE_SLACK;

pub(super) type Token = [u8; TOKEN_BYTES];
pub(super) type Nonce = [u8; NONCE_BYTES];
pub(super) type Proof = [u8; PROOF_BYTES];

/// Whose proof an HMAC is, so one cannot be replayed as the other.
#[derive(Clone, Copy)]
pub(super) enum Side {
    Server,
    Client,
}

impl Side {
    fn label(self) -> &'static [u8] {
        match self {
            Self::Server => b"soyeht-local-2 server",
            Self::Client => b"soyeht-local-2 client",
        }
    }

    fn refusal(self) -> io::Error {
        let message = match self {
            Self::Server => "the endpoint does not know the secret",
            Self::Client => "the client does not know the secret",
        };
        io::Error::new(io::ErrorKind::PermissionDenied, message)
    }
}

pub(super) fn random<const N: usize>() -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|error| io::Error::other(error.to_string()))?;
    Ok(bytes)
}

fn mac(token: &Token, side: Side, client: &Nonce, server: &Nonce) -> io::Result<Hmac<Sha256>> {
    let mut mac = Hmac::<Sha256>::new_from_slice(token)
        .map_err(|_| io::Error::other("the secret has an invalid length"))?;
    mac.update(side.label());
    mac.update(client);
    mac.update(server);
    Ok(mac)
}

pub(super) fn proof(
    token: &Token,
    side: Side,
    client: &Nonce,
    server: &Nonce,
) -> io::Result<Proof> {
    Ok(mac(token, side, client, server)?
        .finalize()
        .into_bytes()
        .into())
}

/// Checks `presented` in constant time.
pub(super) fn verify(
    token: &Token,
    side: Side,
    client: &Nonce,
    server: &Nonce,
    presented: &Proof,
) -> io::Result<()> {
    mac(token, side, client, server)?
        .verify_slice(presented)
        .map_err(|_| side.refusal())
}

/// The listener's answer to a client nonce: its own nonce and its proof, ready to send.
pub(super) fn answer(
    token: &Token,
    client: &Nonce,
) -> io::Result<(Nonce, [u8; NONCE_BYTES + PROOF_BYTES])> {
    let server = random::<NONCE_BYTES>()?;
    let mut reply = [0; NONCE_BYTES + PROOF_BYTES];
    reply[..NONCE_BYTES].copy_from_slice(&server);
    reply[NONCE_BYTES..].copy_from_slice(&proof(token, Side::Server, client, &server)?);
    Ok((server, reply))
}

/// The connections that are mid-exchange, oldest first.
pub(super) struct Admission<T> {
    capacity: usize,
    next: u64,
    entries: VecDeque<(u64, T)>,
}

impl<T> Admission<T> {
    pub(super) fn new(capacity: usize) -> Self {
        Self {
            capacity,
            next: 0,
            entries: VecDeque::new(),
        }
    }

    /// Adds a connection and returns its number. At capacity the oldest one is returned too, to
    /// be closed: a connection that is still waiting after the others have come and gone is the
    /// one least likely to be a client.
    pub(super) fn admit(&mut self, item: T) -> (u64, Option<T>) {
        let evicted = if self.entries.len() >= self.capacity {
            self.entries.pop_front().map(|(_, old)| old)
        } else {
            None
        };
        self.next += 1;
        self.entries.push_back((self.next, item));
        (self.next, evicted)
    }

    /// Forgets a connection whose exchange ended. It returns whether the connection was still
    /// admitted: `false` means it was evicted to make room, and its owner has closed it or is
    /// about to.
    pub(super) fn release(&mut self, number: u64) -> bool {
        let before = self.entries.len();
        self.entries.retain(|(entry, _)| *entry != number);
        self.entries.len() < before
    }

    /// Forgets the connections `keep` rejects. Only the asynchronous flavour sweeps its
    /// finished handshakes this way.
    #[cfg(all(feature = "tokio", any(windows, test)))]
    pub(super) fn retain(&mut self, mut keep: impl FnMut(&T) -> bool) {
        self.entries.retain(|(_, item)| keep(item));
    }
}

fn hex(token: &Token) -> String {
    token.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex(text: &str) -> Option<Token> {
    if text.len() != TOKEN_BYTES * 2 || !text.is_ascii() {
        return None;
    }
    let mut token = [0; TOKEN_BYTES];
    for (slot, pair) in token.iter_mut().zip(text.as_bytes().chunks(2)) {
        let high = char::from(pair[0]).to_digit(16)?;
        let low = char::from(pair[1]).to_digit(16)?;
        // Both digits are below 16, so the byte cannot overflow.
        *slot = (high << 4 | low) as u8;
    }
    Some(token)
}

/// A stream the exchange runs on. Each flavour of the local endpoint has one; the exchange is
/// written once, over this.
pub(super) trait Proving: Sized {
    /// Gives the next read and the next write at most `timeout`; `None` lifts the limit.
    fn limit(&self, timeout: Option<Duration>) -> io::Result<()>;
    /// A second handle on the same connection.
    fn duplicate(&self) -> io::Result<Self>;
    /// Ends the connection in both directions. The peer may have closed it already; either way it
    /// ends here, so a failure is no news.
    fn close(&self);
    /// What the connection needs once the peer is proved and before the caller's traffic begins.
    fn established(&self) -> io::Result<()> {
        Ok(())
    }
}

/// The methods of [`Proving`] that every stream has the same way.
macro_rules! shared_proving_methods {
    () => {
        fn limit(&self, timeout: Option<Duration>) -> io::Result<()> {
            self.set_read_timeout(timeout)?;
            self.set_write_timeout(timeout)
        }

        fn duplicate(&self) -> io::Result<Self> {
            self.try_clone()
        }

        fn close(&self) {
            drop(self.shutdown(std::net::Shutdown::Both));
        }
    };
}

impl Proving for TcpStream {
    shared_proving_methods!();

    fn established(&self) -> io::Result<()> {
        self.set_nodelay(true)
    }
}

#[cfg(unix)]
impl Proving for UnixStream {
    shared_proving_methods!();
}

/// Gives the next read and write on `stream` what is left of `deadline`.
fn within<S: Proving>(stream: &S, deadline: Instant) -> io::Result<()> {
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return Err(io::ErrorKind::TimedOut.into());
    }
    stream.limit(Some(left))
}

/// Reads `N` bytes before `deadline`. What is left of it is set again for each read: a limit set
/// once would start over with every byte, for a peer that sends them one at a time.
fn receive<S, const N: usize>(stream: &S, deadline: Instant) -> io::Result<[u8; N]>
where
    S: Proving,
    for<'a> &'a S: Read,
{
    let mut bytes = [0; N];
    let mut filled = 0;
    while filled < N {
        within(stream, deadline)?;
        match (&*stream).read(&mut bytes[filled..]) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(count) => filled += count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(bytes)
}

/// Writes `bytes` before `deadline`. They are at most a nonce and a proof on a connection that
/// has carried nothing else that way, so one write takes them all.
fn send<S>(stream: &S, deadline: Instant, bytes: &[u8]) -> io::Result<()>
where
    S: Proving,
    for<'a> &'a S: Write,
{
    within(stream, deadline)?;
    (&*stream).write_all(bytes)
}

/// The listener's half of the exchange on a new connection; on success the stream is ready for
/// the caller's own traffic.
pub(super) fn serve<S>(stream: &S, token: &Token) -> io::Result<()>
where
    S: Proving,
    for<'a> &'a S: Read + Write,
{
    let deadline = Instant::now() + HANDSHAKE_TIMEOUT;
    let client = receive::<S, NONCE_BYTES>(stream, deadline)?;
    let (server, reply) = answer(token, &client)?;
    send(stream, deadline, &reply)?;
    let presented = receive::<S, PROOF_BYTES>(stream, deadline)?;
    verify(token, Side::Client, &client, &server, &presented)?;
    stream.limit(None)?;
    stream.established()
}

/// The client's half of the exchange on a connection to a listener, finished by `deadline`. The
/// client sends only a nonce until the listener has proved that it knows the secret, and sends
/// nothing more to one that cannot.
pub(super) fn prove<S>(stream: &S, token: &Token, deadline: Instant) -> io::Result<()>
where
    S: Proving,
    for<'a> &'a S: Read + Write,
{
    let client = random::<NONCE_BYTES>()?;
    send(stream, deadline, &client)?;
    let server = receive::<S, NONCE_BYTES>(stream, deadline)?;
    let presented = receive::<S, PROOF_BYTES>(stream, deadline)?;
    verify(token, Side::Server, &client, &server, &presented)?;
    send(
        stream,
        deadline,
        &proof(token, Side::Client, &client, &server)?,
    )?;
    stream.limit(None)
}

/// Writes the secret of a Unix socket to the file at `path`: owner-only from its first byte,
/// replacing the one a supervisor that is gone left. The line is `soyeht-local-2 secret <hex>`.
#[cfg(unix)]
pub(super) fn write_secret(path: &Path, token: &Token) -> io::Result<()> {
    let text = format!("{MAGIC} {SECRET} {}\n", hex(token));
    crate::fs::write_atomic(path, text.as_bytes(), crate::fs::WriteMode::OwnerOnly)
}

/// Opens an owner-only endpoint or secret file without following a link, and reads at most `limit`
/// bytes from it. A link, a file others can reach, or a file larger than `limit` is refused.
fn open_private_text(path: &Path, limit: u64) -> io::Result<(File, String)> {
    let file = OpenOptions::new().read(true).open_no_follow(path)?;
    if !crate::fs::file_is_owner_only(&file)? {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the endpoint file is not owner-only",
        ));
    }
    let mut text = String::new();
    (&file).take(limit + 1).read_to_string(&mut text)?;
    if text.len() as u64 > limit {
        return Err(invalid());
    }
    Ok((file, text))
}

/// The secret in the file at `path`. A file that anyone else could read or write is refused: it
/// proves nothing about who holds the secret.
#[cfg(unix)]
pub(super) fn read_secret(path: &Path) -> io::Result<Token> {
    let (_, text) = open_private_text(path, SECRET_FILE_BYTES + SECRET_FILE_SLACK)?;
    let (kind, token) = parse_line(&text)?;
    if kind == SECRET {
        Ok(token)
    } else {
        Err(invalid())
    }
}

/// The word between the magic and the secret, and the secret, of the one line of an endpoint
/// file (a port) or of a secret file (`secret`).
fn parse_line(text: &str) -> io::Result<(&str, Token)> {
    let mut fields = text.split_whitespace();
    let (Some(MAGIC), Some(middle), Some(token), None) =
        (fields.next(), fields.next(), fields.next(), fields.next())
    else {
        return Err(invalid());
    };
    Ok((middle, unhex(token).ok_or_else(invalid)?))
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "not a local endpoint file")
}

/// Replaces an endpoint file left by a dead process; refuses any other file.
#[cfg(any(windows, test))]
fn clear_stale(path: &Path) -> Result<(), BindError> {
    super::clear_stale(path, |metadata| {
        metadata.is_file()
            && fs::read_to_string(path).is_ok_and(|text| text.starts_with("soyeht-local-"))
    })
}

/// The lock of a published endpoint file, kept for as long as its listener lives.
#[cfg(any(windows, test))]
#[must_use = "the endpoint reads as stale once this is dropped"]
pub(super) struct Alive(#[allow(dead_code)] File);

/// A lock lasts as long as any descriptor of its open file, and on Unix a child that another test
/// thread is starting holds a copy of every descriptor until it runs its program. So closing does
/// not say when the lock is gone: dropping releases it first. Only tests have this type on Unix.
/// Windows passes no lock to a child, and keeps the close alone.
#[cfg(all(test, unix))]
impl Drop for Alive {
    fn drop(&mut self) {
        self.0.unlock().expect("unlock the endpoint file");
    }
}

/// Writes the endpoint file for a listener on `port`, owner-only, replacing a stale one. The
/// lock is taken before the file appears under its name, so a client that can read the file
/// and take its lock is looking at a listener that is gone. The file holds the secret, so it is
/// owner-only from its first byte ([`crate::fs::WriteMode::OwnerOnly`]).
#[cfg(any(windows, test))]
pub(super) fn publish(path: &Path, port: u16, token: &Token) -> Result<Alive, BindError> {
    clear_stale(path)?;
    let text = format!("{MAGIC} {port} {}\n", hex(token));
    let staged =
        crate::fs::stage_replacement(path, text.as_bytes(), crate::fs::WriteMode::OwnerOnly)?;
    // The staged file has a name of its own, so this lock is never contended: two listeners are
    // kept apart by the engine's `engine.lock` singleton, not here. The lock is taken to be held.
    if !crate::fs::try_lock(staged.file())? {
        return Err(io::Error::new(io::ErrorKind::AddrInUse, "the endpoint is in use").into());
    }
    Ok(Alive(staged.commit()?))
}

/// The port and secret in the text of an endpoint file.
#[cfg(any(windows, test))]
fn parse(text: &str) -> io::Result<(SocketAddrV4, Token)> {
    let (port, token) = parse_line(text)?;
    let port = port.parse().map_err(|_| invalid())?;
    Ok((SocketAddrV4::new(Ipv4Addr::LOCALHOST, port), token))
}

/// The port and secret the endpoint file at `path` names. Tests read the file this way.
#[cfg(test)]
pub(super) fn read(path: &Path) -> io::Result<(SocketAddrV4, Token)> {
    parse(&fs::read_to_string(path)?)
}

/// Connects to the endpoint at `path`. The client sends only a nonce until the listener has
/// proved that it knows the secret, and refuses a listener that cannot.
///
/// An endpoint file whose listener is gone is refused at once (`ConnectionRefused`), without
/// asking the network: see the top of this file. A listener that is there but does not answer
/// in time is `TimedOut`.
#[cfg(any(windows, test))]
pub(super) fn connect(path: &Path) -> io::Result<TcpStream> {
    let (file, text) = open_private_text(path, ENDPOINT_FILE_MAX_BYTES)?;
    let (address, token) = parse(&text)?;
    // A lock that cannot be asked about proves nothing, so the connection decides.
    if crate::fs::try_lock(&file).unwrap_or(false) {
        return Err(io::Error::new(
            io::ErrorKind::ConnectionRefused,
            "nothing listens at the endpoint",
        ));
    }
    drop(file);
    let deadline = Instant::now() + HANDSHAKE_TIMEOUT;
    // The listener can end after the question above. The system takes every connection to a port
    // that is listened to on this computer at once, and Windows is silent for as long as this limit
    // about one that is not: no connection in time is a listener that is gone.
    let connected = TcpStream::connect_timeout(&SocketAddr::V4(address), HANDSHAKE_TIMEOUT);
    let stream = connected.map_err(|error| match error.kind() {
        io::ErrorKind::TimedOut => io::ErrorKind::ConnectionRefused.into(),
        _ => error,
    })?;
    stream.set_nodelay(true)?;
    prove(&stream, &token, deadline)?;
    Ok(stream)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_endpoint_file_is_owner_only_whatever_a_stale_one_was_and_leaves_nothing_beside_it() {
        let directory = std::env::temp_dir().join(format!(
            "soyeht-endpoint-file-{}-{}",
            std::process::id(),
            random::<4>().map_or(0, u32::from_le_bytes)
        ));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("endpoint-file");
        fs::write(&path, format!("{MAGIC} 1 {}\n", hex(&[0; TOKEN_BYTES]))).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        }
        let alive = publish(&path, 4242, &[7; TOKEN_BYTES]).unwrap();
        assert!(crate::fs::file_is_owner_only(&File::open(&path).unwrap()).unwrap());
        assert_eq!(read(&path).unwrap().0.port(), 4242);
        assert_eq!(fs::read_dir(&directory).unwrap().count(), 1);
        drop(alive);
        fs::remove_dir_all(&directory).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_dropped_listener_lock_is_free_while_a_starting_child_still_shares_its_file() {
        let directory = crate::testing::scratch_dir("shared-lock");
        let path = directory.join("endpoint-file");
        let alive = publish(&path, 4242, &[7; TOKEN_BYTES]).unwrap();
        // The copy a child holds between its start and its program.
        let shared = alive.0.try_clone().unwrap();
        drop(alive);
        assert!(crate::fs::try_lock(&File::open(&path).unwrap()).unwrap());
        drop(shared);
        fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn a_token_survives_the_endpoint_file_and_a_wrong_one_does_not_verify() {
        let token = random::<TOKEN_BYTES>().unwrap();
        assert_eq!(unhex(&hex(&token)), Some(token));
        assert_eq!(unhex("zz"), None);
        let (client, server) = (random().unwrap(), random().unwrap());
        let good = proof(&token, Side::Server, &client, &server).unwrap();
        verify(&token, Side::Server, &client, &server, &good).unwrap();
        let mut other = token;
        other[TOKEN_BYTES - 1] ^= 1;
        assert!(verify(&other, Side::Server, &client, &server, &good).is_err());
        // A proof for one direction is no proof for the other.
        assert!(verify(&token, Side::Client, &client, &server, &good).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_secret_file_is_read_without_following_a_link_and_never_past_its_size() {
        let directory = crate::testing::scratch_dir("secret-file");
        let path = directory.join("the.secret");
        let token = [9; TOKEN_BYTES];
        write_secret(&path, &token).unwrap();
        assert_eq!(read_secret(&path).unwrap(), token);
        assert_eq!(
            fs::metadata(&path).unwrap().len(),
            SECRET_FILE_BYTES,
            "the size the reader expects is the size the writer makes"
        );

        // A link where the file should be is refused, even to a good file.
        let link = directory.join("link");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert!(read_secret(&link).is_err());

        // A file past its size and the slack is refused without being read whole.
        let large = directory.join("large");
        let mut text = fs::read_to_string(&path).unwrap();
        text.push_str(&" ".repeat(SECRET_FILE_SLACK as usize + 1));
        fs::write(&large, &text).unwrap();
        crate::fs::set_private_file(&large).unwrap();
        assert_eq!(
            read_secret(&large).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }

    /// A peer that sends one byte at a time, each a moment after the one before and well within
    /// the limit of a read, and never stops.
    struct Dripping(std::cell::Cell<usize>);

    const DRIP: Duration = Duration::from_millis(20);

    impl Read for &Dripping {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            std::thread::sleep(DRIP);
            self.0.set(self.0.get() + 1);
            buffer[0] = 0;
            Ok(1)
        }
    }

    impl Proving for Dripping {
        fn limit(&self, _: Option<Duration>) -> io::Result<()> {
            Ok(())
        }

        fn duplicate(&self) -> io::Result<Self> {
            Err(io::ErrorKind::Unsupported.into())
        }

        fn close(&self) {}
    }

    #[test]
    fn a_peer_that_sends_a_byte_at_a_time_does_not_stretch_the_deadline() {
        let peer = Dripping(std::cell::Cell::new(0));
        // A quarter of the time the bytes take. A slow machine makes them take longer, so it can
        // only end the exchange after fewer of them.
        let deadline = Instant::now() + DRIP * NONCE_BYTES as u32 / 4;
        let error = receive::<_, NONCE_BYTES>(&peer, deadline).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(peer.0.get() < NONCE_BYTES, "every byte was waited for");
    }

    #[test]
    fn at_capacity_the_oldest_connection_makes_room() {
        let mut admission = Admission::new(2);
        let (first, none) = admission.admit("first");
        assert!(none.is_none());
        let (_, none) = admission.admit("second");
        assert!(none.is_none());
        let (third, evicted) = admission.admit("third");
        assert_eq!(evicted, Some("first"));
        assert!(!admission.release(first), "the evicted one is gone already");
        assert!(admission.release(third));
        assert!(!admission.release(third));
        let (_, none) = admission.admit("fourth");
        assert!(none.is_none());
    }

    #[test]
    fn connect_refuses_links_non_owner_only_and_oversized_endpoint_files() {
        let directory = crate::testing::scratch_dir("endpoint-guards");
        let path = directory.join("ep.sock");
        let _alive = publish(&path, 4242, &[5; TOKEN_BYTES]).unwrap();
        let link = directory.join("ep.link");
        if crate::fs::symlink(&path, &link).is_ok() {
            assert!(connect(&link).is_err());
        }
        let oversized = directory.join("ep.big");
        let mut content = fs::read_to_string(&path).unwrap();
        content.push_str(&" ".repeat(SECRET_FILE_SLACK as usize + 4));
        crate::fs::write_atomic(
            &oversized,
            content.as_bytes(),
            crate::fs::WriteMode::OwnerOnly,
        )
        .unwrap();
        assert_eq!(
            connect(&oversized).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
            assert_eq!(
                connect(&path).unwrap_err().kind(),
                io::ErrorKind::PermissionDenied
            );
        }
        fs::remove_dir_all(&directory).unwrap();
    }
}
