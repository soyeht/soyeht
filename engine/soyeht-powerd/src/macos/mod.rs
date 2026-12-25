//! The system calls of the helper, and `run`, which puts the pieces together.

mod cf;
mod flag;
pub mod peer;
pub mod signature;

use crate::{
    admission::engine_requirement,
    controller::{Controller, Readings},
    marker::FileMarker,
    server::{Admit, Config, Sensors, Server},
};
use flag::{SystemFlag, thermal_serious};
use soyeht_platform::{
    log,
    power::{
        self,
        helper::{SILENCE, socket_directory, socket_path},
    },
};
use std::{
    ffi::c_int,
    os::unix::{
        ffi::OsStrExt,
        fs::{DirBuilderExt, MetadataExt},
        net::UnixListener,
    },
    path::Path,
    process::ExitCode,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

/// How often the battery and the heat are looked at while the engine is silent between beats.
const TICK: Duration = Duration::from_secs(10);
/// How many connections are served at once: the engine holds one, and a few more can be refused
/// with a `busy` answer, so the flood of a program that connects in a loop costs no more threads.
const MAX_CONNECTIONS: usize = 8;
/// A repeating log line (a refused peer) is written once a window, with its count.
const LOG_WINDOW: Duration = Duration::from_secs(60);
/// Where the log goes: a folder of root's, in a file that rotates (`soyeht_platform::log::to_file`),
/// because nothing else bounds a log of a daemon that runs as root.
const LOG_FOLDER: &str = "/var/log";
const LOG_NAME: &str = "powerd.log";
/// Where the marker lives: a folder of root's that outlives a reboot, as the flag does.
const MARKER_FOLDER: &str = "/var/db";
const MARKER_NAME: &str = "set-by-powerd";

/// What launchd's plist passes in.
#[derive(Debug, PartialEq, Eq)]
pub struct Arguments {
    pub label: String,
    pub engine_identifier: String,
}

fn is_plain(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 128
        && text
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-')
        && !text.contains("..")
        && !text.starts_with('.')
}

/// `--label L --engine-identifier I`, both plain reverse-DNS text that carries the "next" of
/// every identifier of the rewrite (AGENTS.md, "Legacy app"). Anything else is refused: the
/// label becomes the name of two folders of root's.
pub fn parse_arguments(arguments: impl IntoIterator<Item = String>) -> Option<Arguments> {
    let mut arguments = arguments.into_iter();
    let (mut label, mut identifier) = (None, None);
    while let Some(name) = arguments.next() {
        let value = arguments.next()?;
        match name.as_str() {
            "--label" if label.is_none() => label = Some(value),
            "--engine-identifier" if identifier.is_none() => identifier = Some(value),
            _ => return None,
        }
    }
    let (label, engine_identifier) = (label?, identifier?);
    (is_plain(&label)
        && is_plain(&engine_identifier)
        && label.contains("next")
        && engine_identifier.contains("next"))
    .then_some(Arguments {
        label,
        engine_identifier,
    })
}

struct Machine;

impl Sensors for Machine {
    fn read(&self) -> Readings {
        Readings {
            source: power::source(),
            thermal_serious: thermal_serious(),
        }
    }
}

static STOP: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_signal: c_int) {
    STOP.store(true, Ordering::Relaxed);
}

/// Whether a folder of the helper is root's and no one else can put a file in it.
fn is_private_to(metadata: &std::fs::Metadata, owner: u32) -> bool {
    metadata.is_dir() && metadata.uid() == owner && metadata.mode() & 0o022 == 0
}

fn listen(label: &str) -> std::io::Result<UnixListener> {
    let directory = socket_directory(label);
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o755)
        .create(&directory)?;
    // A folder somebody else made first, or one they can write to, is not a place for the socket.
    // `symlink_metadata` does not follow a link that took the folder's place.
    if !is_private_to(&std::fs::symlink_metadata(&directory)?, 0) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "the socket folder is not private to root",
        ));
    }
    let path = socket_path(label);
    match std::fs::remove_file(&path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let listener = UnixListener::bind(&path)?;
    // Connecting needs write access to the socket; who may connect is decided by the peer's user
    // and code, not by this mode. A link put in the socket's place is not followed.
    let name = std::ffi::CString::new(path.as_os_str().as_bytes())
        .map_err(|_| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
    // SAFETY: `name` is a NUL-terminated path that outlives the call.
    let changed = unsafe {
        libc::fchmodat(
            libc::AT_FDCWD,
            name.as_ptr(),
            0o666,
            libc::AT_SYMLINK_NOFOLLOW,
        )
    };
    if changed != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(listener)
}

fn admission(engine_identifier: &str) -> Arc<dyn Admit> {
    let code = match signature::own_team() {
        // An unsigned development build: the user check stays, the code check cannot be made.
        None => {
            log::event("powerd.unsigned_build", &[]);
            peer::CodeCheck::Skipped
        }
        // Signed, so the engine's code is required: when the requirement cannot be made, nobody
        // is let in rather than everybody.
        Some(team) => match engine_requirement(engine_identifier, &team)
            .and_then(|text| signature::Requirement::new(&text))
        {
            Some(requirement) => peer::CodeCheck::Requirement(requirement),
            None => {
                log::event("powerd.requirement_failed", &[]);
                peer::CodeCheck::RefuseAll
            }
        },
    };
    Arc::new(peer::Console::new(code))
}

pub fn run(arguments: impl IntoIterator<Item = String>) -> ExitCode {
    let Some(arguments) = parse_arguments(arguments) else {
        log::event("powerd.bad_arguments", &[]);
        return ExitCode::FAILURE;
    };
    let log_file = Path::new(LOG_FOLDER).join(&arguments.label).join(LOG_NAME);
    if let Err(error) = log::to_file(&log_file) {
        log::event(
            "powerd.log_file_failed",
            &[("kind", &format!("{:?}", error.kind()))],
        );
    }
    let marker = FileMarker::new(
        Path::new(MARKER_FOLDER)
            .join(&arguments.label)
            .join(MARKER_NAME),
    );
    let mut controller = Controller::new(Box::new(SystemFlag), Box::new(marker));
    controller.recover();
    let listener = match listen(&arguments.label) {
        Ok(listener) => listener,
        Err(error) => {
            log::event(
                "powerd.listen_failed",
                &[("kind", &format!("{:?}", error.kind()))],
            );
            return ExitCode::FAILURE;
        }
    };
    let handler: extern "C" fn(c_int) = on_signal;
    for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
        // SAFETY: the handler only stores into an atomic, which is allowed in a signal handler.
        unsafe { libc::signal(signal, handler as libc::sighandler_t) };
    }
    let server = Arc::new(Server::new(
        controller,
        Arc::new(Machine),
        admission(&arguments.engine_identifier),
        Config {
            silence: SILENCE,
            tick: TICK,
            max_connections: MAX_CONNECTIONS,
            log_window: LOG_WINDOW,
        },
    ));
    log::event("powerd.started", &[]);
    server.serve(&listener, &STOP);
    // ignored: the socket file is recreated at the next start; the flag is already clear
    let _ = std::fs::remove_file(socket_path(&arguments.label));
    log::event("powerd.stopped", &[]);
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|text| (*text).to_owned()).collect()
    }

    #[test]
    fn a_folder_is_private_when_it_is_the_owners_and_nobody_else_can_write_in_it() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("powerd-private-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        // SAFETY: `getuid` takes nothing and cannot fail.
        let me = unsafe { libc::getuid() };
        for (mode, private) in [(0o755, true), (0o700, true), (0o775, false), (0o777, false)] {
            std::fs::set_permissions(&root, std::fs::Permissions::from_mode(mode)).unwrap();
            let metadata = std::fs::symlink_metadata(&root).unwrap();
            assert_eq!(is_private_to(&metadata, me), private, "mode {mode:o}");
        }
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
        let metadata = std::fs::symlink_metadata(&root).unwrap();
        assert!(!is_private_to(&metadata, me + 1), "another owner");
        let link = root.join("link");
        std::os::unix::fs::symlink(&root, &link).unwrap();
        assert!(
            !is_private_to(&std::fs::symlink_metadata(&link).unwrap(), me),
            "a link"
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn the_arguments_launchd_passes_are_read() {
        assert_eq!(
            parse_arguments(args(&[
                "--label",
                "example.next.powerd",
                "--engine-identifier",
                "example.next.engine"
            ])),
            Some(Arguments {
                label: "example.next.powerd".into(),
                engine_identifier: "example.next.engine".into()
            })
        );
    }

    #[test]
    fn anything_else_is_refused() {
        for list in [
            args(&[]),
            args(&["--label", "example.next.powerd"]),
            args(&[
                "--label",
                "../etc",
                "--engine-identifier",
                "example.next.engine",
            ]),
            args(&[
                "--label",
                "example.next/x",
                "--engine-identifier",
                "example.next.engine",
            ]),
            args(&[
                "--label",
                "example.powerd",
                "--engine-identifier",
                "example.next.engine",
            ]),
            args(&[
                "--label",
                "example.next.powerd",
                "--engine-identifier",
                "example.engine",
            ]),
            args(&[
                "--label",
                "a.next",
                "--label",
                "b.next",
                "--engine-identifier",
                "c.next",
            ]),
            args(&[
                "--label",
                "example.next.powerd",
                "--engine-identifier",
                "x.next",
                "--extra",
                "1",
            ]),
            args(&["--label"]),
        ] {
            assert_eq!(parse_arguments(list.clone()), None, "{list:?}");
        }
    }
}
