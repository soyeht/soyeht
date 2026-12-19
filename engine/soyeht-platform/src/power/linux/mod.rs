//! systemd-logind inhibitor locks, asked for over the system bus.
//!
//! `Inhibit` on `org.freedesktop.login1` gives back a file descriptor, and the lock lasts as long
//! as a descriptor of that file is open: closing it, or the process ending, releases it. Two locks
//! are asked for:
//!
//! - `sleep:idle`, mode `block`: the system is not suspended or hibernated by anything a person
//!   did not ask for, and the session is not taken for idle. The screen is left to its own timers.
//!   Without this one there is no hold.
//! - `handle-lid-switch`, mode `block`: closing the lid of a laptop does not suspend it. logind's
//!   policy lets an ordinary user ask for it on a system with the default polkit rules; where it
//!   says no, the hold is made without it and [`Hold::lid`](super::Hold::lid) is
//!   false.
//!
//! The bus is spoken to directly ([`wire`]): one call needs a Unix socket, the `EXTERNAL`
//! authentication and a method call that carries a descriptor back, and a bus library would add
//! dozens of crates to the engine for it. The connection is closed once the descriptors are
//! here.

mod supply;
mod wire;

use super::Error;
use std::{
    io::{self, Read, Write},
    mem,
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
        unix::net::UnixStream,
    },
    path::Path,
    time::Duration,
};
use wire::{Answer, Call, Message};

/// Where the system bus listens when `DBUS_SYSTEM_BUS_ADDRESS` says nothing.
const DEFAULT_BUS: &str = "/run/dbus/system_bus_socket";
/// The most a step of the conversation with the bus waits.
const STEP: Duration = Duration::from_secs(5);
/// What a message may weigh: the bus's own limit is far above anything logind sends here.
const MAX_MESSAGE: usize = 1 << 16;
/// The longest line of the authentication dialogue.
const MAX_LINE: usize = 300;
/// How much one read of the socket takes.
const READ: usize = 2048;
/// The descriptors one read may bring.
const MAX_FDS: usize = 8;

const BUS: Call<'static> = Call {
    destination: "org.freedesktop.DBus",
    path: "/org/freedesktop/DBus",
    interface: "org.freedesktop.DBus",
    member: "Hello",
};
const LOGIND: Call<'static> = Call {
    destination: "org.freedesktop.login1",
    path: "/org/freedesktop/login1",
    interface: "org.freedesktop.login1.Manager",
    member: "Inhibit",
};
const WHO: &str = "Soyeht";

/// The inhibitor locks: dropping a descriptor releases its lock.
#[derive(Debug)]
pub(super) struct Hold {
    _locks: Vec<OwnedFd>,
}

pub(super) fn acquire(reason: &str, _home: &Path) -> Result<(Hold, bool), Error> {
    let mut bus = Bus::connect()?;
    bus.hello()?;
    let sleep = bus.inhibit("sleep:idle", reason)?;
    // Best effort: the lock that keeps a closed lid from suspending is not the hold, and a system
    // whose policy says no still keeps the system awake while the lid is open.
    let lid = match bus.inhibit("handle-lid-switch", reason) {
        Ok(lock) => Some(lock),
        Err(error) => {
            crate::log::failure("platform.power_lid_lock_refused", &error);
            None
        }
    };
    let covered = lid.is_some();
    let mut locks = vec![sleep];
    locks.extend(lid);
    Ok((Hold { _locks: locks }, covered))
}

pub(super) fn recover(_home: &Path) {}

pub(super) fn source() -> super::Source {
    supply::read(std::path::Path::new(supply::SUPPLIES))
}

/// An authenticated connection to the system bus that has said hello.
struct Bus {
    stream: UnixStream,
    serial: u32,
    pending: Vec<u8>,
    fds: Vec<OwnedFd>,
}

impl Bus {
    fn connect() -> Result<Self, Error> {
        let stream = UnixStream::connect(bus_path()).map_err(|error| match error.kind() {
            io::ErrorKind::NotFound
            | io::ErrorKind::ConnectionRefused
            | io::ErrorKind::PermissionDenied => Error::Unavailable,
            _ => Error::Io,
        })?;
        stream.set_read_timeout(Some(STEP)).map_err(|_| Error::Io)?;
        stream
            .set_write_timeout(Some(STEP))
            .map_err(|_| Error::Io)?;
        let mut bus = Self {
            stream,
            serial: 0,
            pending: Vec::new(),
            fds: Vec::new(),
        };
        bus.authenticate()?;
        Ok(bus)
    }

    /// `EXTERNAL` authentication with the user id, then the agreement to pass descriptors.
    fn authenticate(&mut self) -> Result<(), Error> {
        // SAFETY: `geteuid` takes nothing and cannot fail.
        let uid = unsafe { libc::geteuid() };
        let identity: String = uid
            .to_string()
            .bytes()
            .map(|digit| format!("{digit:02x}"))
            .collect();
        self.write(format!("\0AUTH EXTERNAL {identity}\r\n").as_bytes())?;
        if !self.line()?.starts_with("OK ") {
            return Err(Error::Refused);
        }
        self.write(b"NEGOTIATE_UNIX_FD\r\n")?;
        if self.line()? != "AGREE_UNIX_FD" {
            return Err(Error::Unavailable);
        }
        self.write(b"BEGIN\r\n")
    }

    fn write(&mut self, bytes: &[u8]) -> Result<(), Error> {
        self.stream.write_all(bytes).map_err(|_| Error::Io)
    }

    /// One line of the authentication dialogue, without its line end. The bus says nothing more
    /// until it is answered, so nothing past the line is read.
    fn line(&mut self) -> Result<String, Error> {
        let mut line = Vec::new();
        let mut byte = [0u8; 1];
        while !line.ends_with(b"\r\n") {
            if line.len() > MAX_LINE {
                return Err(Error::Io);
            }
            self.stream.read_exact(&mut byte).map_err(|_| Error::Io)?;
            line.push(byte[0]);
        }
        line.truncate(line.len() - 2);
        Ok(String::from_utf8_lossy(&line).into_owned())
    }

    fn hello(&mut self) -> Result<(), Error> {
        self.call(&BUS, "", &[]).map(|_| ())
    }

    /// `Inhibit(what, who, reason, "block")`: the descriptor of the lock.
    fn inhibit(&mut self, what: &str, reason: &str) -> Result<OwnedFd, Error> {
        let body = wire::inhibit_body(what, WHO, reason, "block");
        let (signature, fds, body) = self.call(&LOGIND, "ssss", &body)?;
        let index = wire::fd_index(&body).ok_or(Error::Io)? as usize;
        if signature != "h" {
            return Err(Error::Io);
        }
        // The index counts the descriptors of this message only.
        fds.into_iter().nth(index).ok_or(Error::Io)
    }

    /// Sends a call and reads until its answer arrives. The descriptors that came with the answer
    /// are returned with it: each message takes the ones it says it carries, in the order they
    /// arrived, so one message's descriptors are never taken for another's.
    fn call(
        &mut self,
        call: &Call<'_>,
        signature: &str,
        body: &[u8],
    ) -> Result<(String, Vec<OwnedFd>, Vec<u8>), Error> {
        self.serial += 1;
        let serial = self.serial;
        self.write(&wire::method_call(serial, call, signature, body))?;
        loop {
            let message = self.next()?;
            let message = wire::read(&message).map_err(|_| Error::Io)?;
            let carried = match &message {
                Message::Answer {
                    answer: Answer::Return { fds, .. },
                    ..
                } => *fds as usize,
                _ => 0,
            };
            let carried: Vec<OwnedFd> = self.fds.drain(..carried.min(self.fds.len())).collect();
            match message {
                Message::Answer { to, answer } if to == serial => {
                    return match answer {
                        Answer::Return {
                            signature, body, ..
                        } => Ok((signature, carried, body)),
                        Answer::Error(name) => Err(refusal(&name)),
                    };
                }
                Message::Answer { .. } | Message::Other => (),
            }
        }
    }

    /// The next whole message, reading as many bytes (and descriptors) as it takes.
    fn next(&mut self) -> Result<Vec<u8>, Error> {
        loop {
            if let Some(size) = wire::length(&self.pending).map_err(|_| Error::Io)? {
                if size > MAX_MESSAGE {
                    return Err(Error::Io);
                }
                if self.pending.len() >= size {
                    let rest = self.pending.split_off(size);
                    return Ok(mem::replace(&mut self.pending, rest));
                }
            }
            let mut chunk = [0u8; READ];
            let read = receive(self.stream.as_raw_fd(), &mut chunk, &mut self.fds)
                .map_err(|_| Error::Io)?;
            if read == 0 {
                return Err(Error::Io);
            }
            self.pending.extend_from_slice(&chunk[..read]);
        }
    }
}

/// What a D-Bus error says about the request: a bus with no login manager behind it is a system
/// that cannot be asked, and any other error is the system saying no.
fn refusal(name: &str) -> Error {
    match name {
        "org.freedesktop.DBus.Error.ServiceUnknown"
        | "org.freedesktop.DBus.Error.NameHasNoOwner" => Error::Unavailable,
        _ => Error::Refused,
    }
}

fn bus_path() -> String {
    std::env::var("DBUS_SYSTEM_BUS_ADDRESS")
        // ignored: an address that is not text is no address, and the default applies
        .ok()
        .as_deref()
        .and_then(path_of)
        .unwrap_or_else(|| DEFAULT_BUS.to_owned())
}

/// The socket path of an address such as `unix:path=/run/dbus/system_bus_socket`, when it is the
/// first, and only, kind this speaks to.
fn path_of(address: &str) -> Option<String> {
    let rest = address.strip_prefix("unix:")?;
    let path = rest
        .split(',')
        .find_map(|part| part.strip_prefix("path="))?;
    (!path.is_empty() && !path.contains(['\0', ';'])).then(|| path.to_owned())
}

/// Reads up to `buffer.len()` bytes from the socket, and keeps the descriptors that came with
/// them in `fds`.
fn receive(socket: RawFd, buffer: &mut [u8], fds: &mut Vec<OwnedFd>) -> io::Result<usize> {
    let mut control = [0u8; 256];
    let mut vector = libc::iovec {
        iov_base: buffer.as_mut_ptr().cast(),
        iov_len: buffer.len(),
    };
    // SAFETY: an all-zero `msghdr` is a valid empty one; the fields that matter are set below.
    let mut header: libc::msghdr = unsafe { mem::zeroed() };
    header.msg_iov = &raw mut vector;
    header.msg_iovlen = 1;
    header.msg_control = control.as_mut_ptr().cast();
    header.msg_controllen = control.len() as _;
    // SAFETY: `header` points at live buffers of the sizes it says, for the whole call.
    let read = unsafe { libc::recvmsg(socket, &raw mut header, libc::MSG_CMSG_CLOEXEC) };
    if read < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `header` is the one the call filled in; the walk stays inside `control`.
    unsafe {
        let mut message = libc::CMSG_FIRSTHDR(&raw const header);
        while !message.is_null() {
            let (level, kind) = ((*message).cmsg_level, (*message).cmsg_type);
            let length = (*message).cmsg_len as usize;
            if length < libc::CMSG_LEN(0) as usize {
                break;
            }
            if level == libc::SOL_SOCKET && kind == libc::SCM_RIGHTS {
                let size = length - libc::CMSG_LEN(0) as usize;
                let first = libc::CMSG_DATA(message).cast::<RawFd>();
                for index in 0..size / mem::size_of::<RawFd>() {
                    let fd = first.add(index).read_unaligned();
                    // Past the cap the descriptor is closed, not kept.
                    if fds.len() < MAX_FDS {
                        fds.push(OwnedFd::from_raw_fd(fd));
                    } else {
                        drop(OwnedFd::from_raw_fd(fd));
                    }
                }
            }
            message = libc::CMSG_NXTHDR(&raw const header, message);
        }
    }
    // Descriptors that did not fit were closed by the system and the ones that did are kept above.
    if header.msg_flags & libc::MSG_CTRUNC != 0 {
        return Err(io::Error::other("the descriptors of a message were cut"));
    }
    Ok(read as usize)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn the_bus_address_names_a_socket_path() {
        assert_eq!(
            path_of("unix:path=/run/dbus/system_bus_socket"),
            Some("/run/dbus/system_bus_socket".into())
        );
        assert_eq!(
            path_of("unix:guid=abc,path=/tmp/bus"),
            Some("/tmp/bus".into())
        );
        for other in [
            "tcp:host=localhost",
            "unix:abstract=/tmp/x",
            "unix:path=",
            "path=/x",
        ] {
            assert_eq!(path_of(other), None, "{other}");
        }
    }

    #[test]
    fn only_a_missing_login_manager_is_unavailable() {
        assert_eq!(
            refusal("org.freedesktop.DBus.Error.ServiceUnknown"),
            Error::Unavailable
        );
        assert_eq!(
            refusal("org.freedesktop.DBus.Error.AccessDenied"),
            Error::Refused
        );
    }

    /// The names of the locks the system lists, which `systemd-inhibit --list` prints with the
    /// reason each was asked for.
    fn listed() -> Option<String> {
        let output = Command::new("systemd-inhibit")
            .args(["--list", "--no-pager"])
            .output()
            .ok()?;
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
    }

    #[test]
    fn the_login_manager_lists_the_locks_while_they_are_held_and_not_after() {
        let Some(before) = listed() else {
            // A machine without systemd-logind has nothing to list; the seam says so as a kind.
            assert!(matches!(
                super::super::keep_awake("x", Path::new(".")),
                Err(Error::Unavailable | Error::Io | Error::Refused)
            ));
            return;
        };
        let reason = format!("Soyeht platform test {}", std::process::id());
        assert!(!before.contains(&reason));
        let hold = match super::super::keep_awake(&reason, Path::new(".")) {
            Ok(hold) => hold,
            // The default policy of the login manager lets only a process that belongs to a
            // login session, or to the user's own manager, take the lock; a test run from a
            // service of the system has neither.
            Err(Error::Refused) => return,
            Err(error) => panic!("{error:?}"),
        };
        let held = listed().unwrap();
        let lines: Vec<&str> = held.lines().filter(|line| line.contains(&reason)).collect();
        assert!(
            lines.iter().any(|line| line.contains("sleep:idle")),
            "{held}"
        );
        assert_eq!(
            hold.lid() == super::super::Lid::Covered,
            lines.iter().any(|line| line.contains("handle-lid-switch")),
            "{held}"
        );
        drop(hold);
        assert!(!listed().unwrap().contains(&reason));
    }
}
