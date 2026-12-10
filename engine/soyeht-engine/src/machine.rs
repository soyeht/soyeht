//! What the engine says of where it runs: whether paired devices can reach it (ADR 0078) and, for
//! a client that shows several engines (contract 22, section 6), the machine in `welcome` and
//! whether the engine goes on when the account's last session ends, in the answer of
//! `engine.status`.
//!
//! Both come from the system and are read off the Core lock (ADR 0079): the machine once, before
//! the engine accepts a connection, and the answer about the logout then and every minute after,
//! because an administrator can change it while the engine runs.

use crate::{
    core_lock::{self, Shared},
    errors::Result,
    pairing_approval::readable_name,
};
use serde_json::Value;
use soyeht_platform::{log, session};
use soyeht_protocol::{EngineMachine, EngineReachability, MachineSystem};
use std::time::Duration;

/// How long the engine waits for the machine's name before it accepts connections without it. The
/// user database may be a directory service that does not answer.
const LEARN_DEADLINE: Duration = Duration::from_secs(2);
/// How often the answer about the logout is read again.
const LOGOUT_PERIOD: Duration = Duration::from_secs(60);

/// What the Core holds of where it runs.
#[derive(Debug)]
pub(crate) struct Host {
    reachability: EngineReachability,
    machine: Option<EngineMachine>,
    keeps_running_after_logout: Option<bool>,
}

impl Host {
    /// An engine that listens on loopback only and has asked its system nothing yet.
    pub(crate) fn new() -> Self {
        Self {
            reachability: crate::network::loopback_only(),
            machine: None,
            keeps_running_after_logout: None,
        }
    }

    /// Whether paired devices can reach this engine.
    pub(crate) fn reachability(&self) -> &EngineReachability {
        &self.reachability
    }

    /// Records what the listeners found. Returns whether it differs from what was held.
    pub(crate) fn reach(&mut self, reachability: EngineReachability) -> bool {
        let changed = self.reachability != reachability;
        self.reachability = reachability;
        changed
    }

    /// The machine, for `welcome`.
    pub(crate) fn machine(&self) -> Option<EngineMachine> {
        self.machine.clone()
    }

    /// The answer of `engine.status` with the answer about the logout, when the system gave one.
    pub(crate) fn in_status(&self, mut status: Value) -> Value {
        if let Some(keeps) = self.keeps_running_after_logout {
            status["keepsRunningAfterLogout"] = Value::Bool(keeps);
        }
        status
    }
}

/// The system the engine was built for, or `None` for one the contract does not name.
fn system() -> Option<MachineSystem> {
    match std::env::consts::OS {
        "macos" => Some(MachineSystem::Macos),
        "linux" => Some(MachineSystem::Linux),
        "windows" => Some(MachineSystem::Windows),
        _ => None,
    }
}

/// A machine whose system reports the host name `host` and the account name `user`. The name is
/// the host name without its domain (`box.example.org` is `box` to the person), and both names
/// are shown under the device name's rules: what a person cannot read is dropped and the rest is
/// held to that length. A machine with no readable name is not named.
fn described(host: &str, system: MachineSystem, user: Option<&str>) -> Option<EngineMachine> {
    let name = readable_name(host.split('.').next().unwrap_or(host))?;
    Some(EngineMachine {
        name,
        system,
        architecture: Some(std::env::consts::ARCH.to_owned()),
        user: user.and_then(readable_name),
    })
}

/// The machine as the system describes it now. It asks for the host name and the user database.
fn this_machine() -> Option<EngineMachine> {
    let host = soyeht_platform::hostname::get()?;
    let user = match soyeht_platform::user::name() {
        Ok(user) => user,
        Err(error) => {
            log::failure("engine.account_name_lookup_failed", &error);
            None
        }
    };
    described(&host, system()?, user.as_deref())
}

/// Reads the machine before the engine accepts a connection, so that the first `welcome` names
/// it. A system that does not answer within the deadline leaves the machine unnamed.
pub(crate) async fn learn(core: &Shared) -> Result<()> {
    let read = tokio::task::spawn_blocking(this_machine);
    let Ok(Ok(machine)) = tokio::time::timeout(LEARN_DEADLINE, read).await else {
        log::event("engine.machine_not_named", &[]);
        return Ok(());
    };
    core_lock::with(core, "machine", move |state| {
        state.host.machine = machine;
        Ok(())
    })
    .await
}

/// Keeps the answer about the logout current for as long as the engine runs. On a system that
/// never answers it reads nothing and wakes nothing.
pub(crate) async fn follow_logout(core: Shared) -> Result<()> {
    if !session::can_answer() {
        return std::future::pending().await;
    }
    let mut held = None;
    loop {
        // A read that panicked is no answer, like a system that gave none.
        let answer = tokio::task::spawn_blocking(session::keeps_running_after_logout)
            .await
            .unwrap_or_default();
        if answer != held {
            core_lock::with(&core, "logout answer", move |state| {
                state.host.keeps_running_after_logout = answer;
                Ok(())
            })
            .await?;
            held = answer;
        }
        tokio::time::sleep(LOGOUT_PERIOD).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{core::Core, dispatch::Outcome, outbox};
    use serde_json::json;
    use soyeht_protocol::limits;
    use uuid::Uuid;

    #[test]
    fn a_machine_is_named_without_its_domain_and_with_what_a_person_can_read() {
        let machine = described("gpu-box.example.org", MachineSystem::Linux, Some("ana")).unwrap();
        assert_eq!(machine.name, "gpu-box");
        assert_eq!(machine.system, MachineSystem::Linux);
        assert_eq!(
            machine.architecture.as_deref(),
            Some(std::env::consts::ARCH)
        );
        assert_eq!(machine.user.as_deref(), Some("ana"));

        // Text that hides what follows it is dropped, and so is a user name that is only that.
        let hidden = described("st\u{202E}udio", MachineSystem::Macos, Some("\u{202E}")).unwrap();
        assert_eq!(hidden.name, "studio");
        assert_eq!(hidden.user, None);

        let long = described(&"m".repeat(300), MachineSystem::Windows, None).unwrap();
        assert_eq!(long.name.len(), limits::DEVICE_NAME_BYTES);

        for unnamed in ["", ".example.org", "\u{202E}"] {
            assert_eq!(
                described(unnamed, MachineSystem::Linux, None),
                None,
                "{unnamed:?}"
            );
        }
    }

    #[test]
    fn this_build_names_one_of_the_systems_of_the_contract() {
        assert!(system().is_some());
    }

    #[tokio::test]
    async fn the_welcome_names_the_machine_and_the_status_gives_the_logout_answer_when_known() {
        let directory = std::env::temp_dir().join(format!("soyeht-machine-{}", Uuid::new_v4()));
        std::fs::create_dir(&directory).unwrap();
        let mut core = Core::open(&directory).unwrap();
        let greet = |core: &mut Core| {
            let (outbox, _receiver) = outbox::channel();
            let connection = core.connect(true, false, outbox).unwrap();
            let hello = json!({"jsonrpc":"2.0","id":1,"method":"hello","params":{
                "client":"machine-test","clientVersion":"1","protocolVersion":1}});
            let Outcome::Reply(welcome) = core.dispatch(&connection, hello).unwrap() else {
                panic!("hello did not reply");
            };
            let status = json!({"jsonrpc":"2.0","id":2,"method":"engine.status","params":{}});
            let Outcome::Reply(status) = core.dispatch(&connection, status).unwrap() else {
                panic!("engine.status did not reply");
            };
            (welcome, status)
        };

        // An engine that has learned nothing sends what an engine before these fields sent.
        let (welcome, status) = greet(&mut core);
        assert!(welcome.get("machine").is_none());
        assert!(status.get("keepsRunningAfterLogout").is_none());

        core.host.machine = described("gpu-box.lan", MachineSystem::Linux, Some("ana"));
        core.host.keeps_running_after_logout = Some(false);
        let (welcome, status) = greet(&mut core);
        assert_eq!(
            welcome["machine"],
            json!({"name":"gpu-box","system":"linux","architecture":std::env::consts::ARCH,"user":"ana"})
        );
        assert_eq!(status["keepsRunningAfterLogout"], false);
        assert_eq!(status["generation"], core.generation);

        core.host.keeps_running_after_logout = Some(true);
        assert_eq!(greet(&mut core).1["keepsRunningAfterLogout"], true);
        std::fs::remove_dir_all(directory).unwrap();
    }
}
