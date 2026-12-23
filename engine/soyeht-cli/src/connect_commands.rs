//! `soyeht connect [--start]`: the bridge a client on another computer reaches the engine
//! through, over `ssh` (contract 22, section 4.1). It prints no JSON: standard output is the
//! greeting and then the engine's bytes, and the exit status says how it ended.

use soyeht_cli::{
    Result,
    bridge::{Bridge, End, FAILED_EVENT, Services, Started},
};
use soyeht_platform::{log, stdio};
use soyeht_protocol::{
    client_policy::BRIDGE_START_MS,
    profile::{ENGINE_SOCKET, Profile},
};
use soyeht_service::{Component, Error, Layout, Manager, Real, guard};
use std::{path::PathBuf, sync::Arc, time::Duration};

/// The services of this profile, started the way `soyeht service start` starts them.
struct LoginServices {
    layout: Layout,
}

impl LoginServices {
    /// Starts both services, when both are registered: a machine with one of the two is not
    /// registered, and nothing is started on it.
    fn start_both(&self) -> std::result::Result<bool, Error> {
        let manager = Manager::new(&self.layout, &Real);
        for component in Component::START_ORDER {
            if !manager.status(component)?.registered {
                return Ok(false);
            }
        }
        manager.start(&Component::START_ORDER).map(|()| true)
    }
}

impl Services for LoginServices {
    fn start(&self) -> Started {
        match self.start_both() {
            Ok(true) => Started::Asked,
            Ok(false) | Err(Error::NotRegistered) => Started::NotRegistered,
            // The kind of the failure and not its text, which may name paths.
            Err(error) => {
                log::event("cli.connect_start_refused", &[("kind", kind(&error))]);
                Started::Refused
            }
        }
    }
}

/// The kind of a service failure, for the one log line a refused start writes.
fn kind(error: &Error) -> &'static str {
    match error {
        Error::Unrepresentable(_) => "unrepresentable",
        Error::Legacy(_) => "legacy",
        Error::Environment(_) => "environment",
        Error::Unsafe(_) => "unsafe",
        Error::ProgramMissing(_) => "program_missing",
        Error::NotRegistered => "not_registered",
        Error::ManagerUnreachable(_) => "manager_unreachable",
        Error::StillRunning => "still_running",
        Error::DataRefused(_) => "data_refused",
        Error::Io(_) => "io",
        Error::Process(_) => "process",
        Error::Failed { .. } => "failed",
    }
}

/// Runs the bridge on this program's standard streams and returns its exit status.
pub fn execute(profile: &'static Profile, directory: PathBuf, args: &[String]) -> Result<i32> {
    // Whatever the command does, it is only ever to the app's own data (ADR 0112): a directory of
    // the legacy app, or one with no "next", is refused before a lock is taken or a socket opened.
    if guard::require_path("data directory", &directory).is_err() {
        // The message names the path and the person's own rules; the line says only what was refused.
        log::event(FAILED_EVENT, &[("kind", "data_directory")]);
        return Ok(End::Failed.status());
    }
    let start = match args {
        [] => false,
        [flag] if flag == "--start" => true,
        _ => {
            // Only `connect` and `connect --start` exist: the line says so by its kind.
            log::event(FAILED_EVENT, &[("kind", "usage")]);
            return Ok(End::Failed.status());
        }
    };
    let services: Option<Arc<dyn Services>> = match start {
        true => match Layout::current(profile, directory.clone()) {
            Ok(layout) => Some(Arc::new(LoginServices { layout })),
            Err(error) => {
                log::event(FAILED_EVENT, &[("kind", kind(&error))]);
                return Ok(End::Failed.status());
            }
        },
        false => None,
    };
    let bridge = Bridge {
        endpoint: &directory.join(ENGINE_SOCKET),
        directory: &directory,
        services,
        wait: Duration::from_millis(BRIDGE_START_MS),
    };
    match stdio::unbuffered_output() {
        Ok(output) => Ok(bridge.run(std::io::stdin(), output).status()),
        Err(error) => {
            log::failure(FAILED_EVENT, &error);
            Ok(End::Failed.status())
        }
    }
}
