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
        fs::{DirBuilderExt, PermissionsExt},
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

fn listen(label: &str) -> std::io::Result<UnixListener> {
    let directory = socket_directory(label);
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o755)
        .create(&directory)?;
    let path = socket_path(label);
    match std::fs::remove_file(&path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let listener = UnixListener::bind(&path)?;
    // Connecting needs write access to the socket; who may connect is decided by the peer's user
    // and code, not by this mode.
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o666))?;
    Ok(listener)
}

fn admission(engine_identifier: &str) -> Arc<dyn Admit> {
    let requirement = signature::own_team()
        .and_then(|team| engine_requirement(engine_identifier, &team))
        .and_then(|text| signature::Requirement::new(&text));
    if requirement.is_none() {
        // An unsigned development build: the user check stays, the code check cannot be made.
        log::event("powerd.unsigned_build", &[]);
    }
    Arc::new(peer::Console { requirement })
}

pub fn run(arguments: impl IntoIterator<Item = String>) -> ExitCode {
    let Some(arguments) = parse_arguments(arguments) else {
        log::event("powerd.bad_arguments", &[]);
        return ExitCode::FAILURE;
    };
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
