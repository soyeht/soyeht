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
use soyeht_service::{Commands, Component, Error, Layout, Manager, Real, System, guard};
use std::{path::PathBuf, sync::Arc, time::Duration};

/// The services of this profile, started the way `soyeht service start` starts them.
struct LoginServices {
    layout: Layout,
}

impl LoginServices {
    /// Starts both services, when both are registered: a machine with one of the two is not
    /// registered, and nothing is started on it.
    fn start_both(&self, commands: &impl Commands) -> std::result::Result<bool, Error> {
        let manager = Manager::new(&self.layout, commands);
        for component in Component::START_ORDER {
            match manager.status(component) {
                Ok(status) if status.registered => {}
                Ok(_) => return Ok(false),
                // On Windows, `task_status` checks `task_exists` before PowerShell, so an
                // unreachable manager still proves the task is registered (as in `Manager::start`).
                Err(Error::ManagerUnreachable(_)) if self.layout.system == System::Windows => {}
                Err(error) => return Err(error),
            }
        }
        manager.start(&Component::START_ORDER).map(|()| true)
    }
}

impl Services for LoginServices {
    fn start(&self) -> Started {
        match self.start_both(&Real) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use soyeht_platform::testing::scratch_dir;
    use soyeht_service::CommandOutput;
    use std::cell::RefCell;

    struct FakeCommands {
        missing_task: Option<&'static str>,
        calls: RefCell<Vec<String>>,
    }

    impl Commands for FakeCommands {
        fn run(&self, program: &str, args: &[&str]) -> soyeht_service::Result<CommandOutput> {
            self.calls
                .borrow_mut()
                .push(format!("{program} {}", args.join(" ")));
            if program == "powershell.exe" {
                return Ok(CommandOutput {
                    success: false,
                    stderr: "blocked".into(),
                    ..CommandOutput::default()
                });
            }
            let absent = program == "schtasks"
                && args.first() == Some(&"/Query")
                && self
                    .missing_task
                    .is_some_and(|name| args.last() == Some(&name));
            Ok(CommandOutput {
                success: !absent,
                ..CommandOutput::default()
            })
        }
    }

    #[test]
    fn windows_start_both_proceeds_without_powershell_when_both_tasks_exist() {
        let root = scratch_dir("next-connect-win");
        let layout = Layout {
            system: System::Windows,
            profile: &soyeht_protocol::profile::DEV,
            data: root.join("data-next"),
            home: root.join("home"),
            config_home: None,
            user_id: "S-1-5-21-1-2-3-1001".into(),
            user_name: Some("sam".into()),
        };
        for file in [
            "soyeht-ptyd.exe",
            "soyeht-engine.exe",
            "soyeht-service-host.exe",
        ] {
            std::fs::write(root.join(file), "bin").unwrap();
        }
        let commands = FakeCommands {
            missing_task: None,
            calls: RefCell::new(Vec::new()),
        };
        Manager::new(&layout, &commands)
            .install(&root, &Component::START_ORDER)
            .unwrap();
        commands.calls.borrow_mut().clear();

        let services = LoginServices {
            layout: layout.clone(),
        };
        assert!(services.start_both(&commands).unwrap());
        let ran: Vec<String> = commands
            .calls
            .borrow()
            .iter()
            .filter(|line| line.starts_with("schtasks /Run "))
            .cloned()
            .collect();
        assert_eq!(ran.len(), 2, "{ran:?}");

        let partial = FakeCommands {
            missing_task: Some(layout.name(Component::Engine)),
            calls: RefCell::new(Vec::new()),
        };
        assert!(!services.start_both(&partial).unwrap());
        assert!(
            !partial
                .calls
                .borrow()
                .iter()
                .any(|line| line.starts_with("schtasks /Run "))
        );
        std::fs::remove_dir_all(root).unwrap();
    }
}
