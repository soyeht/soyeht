//! What the engine says of where it runs: whether paired devices can reach it (ADR 0078) and, for
//! a client that shows several engines (contract 22, section 6), the machine in `welcome` and
//! whether the engine goes on when the account's last session ends, in the answer of
//! `engine.status`.
//!
//! Both come from the system and are read off the Core lock (ADR 0079), before the engine accepts
//! a connection: the machine once, and the answer about the logout then and every minute after,
//! because an administrator can change it while the engine runs. The user database, which may be
//! a directory service, is asked once and under a deadline; a minute's read looks for one local
//! file.

use crate::{
    core_lock::{self, Shared},
    errors::Result,
    pairing_approval::readable_name,
};
use serde_json::Value;
use soyeht_platform::{log, session::Lingering};
use soyeht_protocol::{EngineMachine, EngineReachability, MachineSystem};
use std::{path::Path, sync::Arc, time::Duration};

/// How long the engine waits for the user database before it accepts connections without the
/// account's name and the answer about the logout. It may be a directory service that does not
/// answer.
const LEARN_DEADLINE: Duration = Duration::from_secs(2);
/// How often the answer about the logout is read again.
const LOGOUT_PERIOD: Duration = Duration::from_secs(60);

/// What the Core holds of where it runs.
#[derive(Debug)]
pub(crate) struct Host {
    reachability: EngineReachability,
    machine: Option<EngineMachine>,
    keeps_running_after_logout: Option<bool>,
    /// The wake lock the engine holds for the agents (`keep_awake`).
    pub(crate) power: crate::keep_awake::State,
}

impl Host {
    /// An engine that listens on loopback only and has asked its system nothing yet. `power` is
    /// the port to the system's wake lock, which is the system's own when a test gives none, and
    /// `grace` the one a test gives in place of the contract's.
    pub(crate) fn new(
        power: Option<Box<dyn crate::keep_awake::AwakePort>>,
        grace: Option<std::time::Duration>,
        directory: &Path,
    ) -> Self {
        Self {
            reachability: crate::network::loopback_only(),
            machine: None,
            keeps_running_after_logout: None,
            power: crate::keep_awake::State::new(
                power.unwrap_or_else(|| Box::new(crate::keep_awake::SystemAwake::new(directory))),
                grace,
            ),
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

/// What the user database and the system say of the account the engine runs as.
#[derive(Debug, Default)]
struct Account {
    user: Option<String>,
    lingering: Option<Lingering>,
    keeps_running_after_logout: Option<bool>,
}

/// Asks the user database for the account's name and the system for the answer about the logout.
fn this_account() -> Account {
    let user = match soyeht_platform::user::name() {
        Ok(user) => user,
        Err(error) => {
            log::failure("engine.account_name_lookup_failed", &error);
            None
        }
    };
    let lingering = user.as_deref().and_then(Lingering::of);
    let keeps_running_after_logout = lingering
        .as_ref()
        .and_then(Lingering::keeps_running_after_logout);
    Account {
        user,
        lingering,
        keeps_running_after_logout,
    }
}

/// The answer about the logout that the engine holds, and how it is read again.
pub(crate) struct Logout {
    held: Option<bool>,
    read: Arc<dyn Fn() -> Option<bool> + Send + Sync>,
}

/// Reads the machine and the first answer about the logout before the engine accepts a
/// connection, so that the first `welcome` and the first `engine.status` carry them. It returns
/// what [`follow_logout`] reads again, or `None` on a system that never answers.
pub(crate) async fn learn(core: &Shared) -> Result<Option<Logout>> {
    let host = soyeht_platform::hostname::get();
    learn_from(core, host, this_account, LEARN_DEADLINE).await
}

/// [`learn`] for a machine whose host name is `host` and whose account `account` reads. A user
/// database that does not answer within `deadline`, or a read that panicked, costs the account's
/// name and the answer about the logout, never the machine's name.
async fn learn_from(
    core: &Shared,
    host: Option<String>,
    account: impl FnOnce() -> Account + Send + 'static,
    deadline: Duration,
) -> Result<Option<Logout>> {
    let read = tokio::task::spawn_blocking(account);
    let account = if let Ok(Ok(account)) = tokio::time::timeout(deadline, read).await {
        account
    } else {
        log::event("engine.account_not_read", &[]);
        Account::default()
    };
    let machine = host
        .zip(system())
        .and_then(|(host, system)| described(&host, system, account.user.as_deref()));
    let held = account.keeps_running_after_logout;
    core_lock::with(core, "machine", move |state| {
        state.host.machine = machine;
        state.host.keeps_running_after_logout = held;
        Ok(())
    })
    .await?;
    Ok(account.lingering.map(|lingering| Logout {
        held,
        read: Arc::new(move || lingering.keeps_running_after_logout()),
    }))
}

/// Keeps the answer about the logout current for as long as the engine runs. On a system that
/// never answers, and for an engine no user manager started, it reads nothing and wakes nothing.
pub(crate) async fn follow_logout(core: Shared, logout: Option<Logout>) -> Result<()> {
    match logout {
        Some(logout) => follow(core, logout, LOGOUT_PERIOD).await,
        None => std::future::pending().await,
    }
}

/// Reads the answer again every `period` and gives the Core one that changed.
async fn follow(core: Shared, logout: Logout, period: Duration) -> Result<()> {
    let Logout { mut held, read } = logout;
    loop {
        tokio::time::sleep(period).await;
        let read = Arc::clone(&read);
        // A read that panicked is no answer, like a system that gave none.
        let answer = tokio::task::spawn_blocking(move || read())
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{core::Core, dispatch::Outcome, outbox};
    use serde_json::json;
    use soyeht_protocol::limits;
    use std::sync::{
        Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    };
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

    fn open() -> (Core, std::path::PathBuf) {
        let directory = std::env::temp_dir().join(format!("soyeht-machine-{}", Uuid::new_v4()));
        std::fs::create_dir(&directory).unwrap();
        (Core::open(&directory).unwrap(), directory)
    }

    /// The answers of `hello` and of `engine.status` to a new local connection.
    fn greet(core: &mut Core) -> (Value, Value) {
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
    }

    #[test]
    fn the_welcome_names_the_machine_and_the_status_gives_the_logout_answer_when_known() {
        let (mut core, directory) = open();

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
        crate::test_paths::remove_after(core, directory);
    }

    #[tokio::test]
    async fn a_user_database_that_does_not_answer_costs_the_account_and_never_the_machines_name() {
        let (core, directory) = open();
        let core = Arc::new(Mutex::new(core));
        let (release, held) = std::sync::mpsc::channel::<()>();
        let silent = move || {
            // Ends when the test drops `release`.
            let _ = held.recv();
            Account::default()
        };
        let host = Some("gpu-box.lan".to_owned());
        let logout = learn_from(&core, host, silent, Duration::from_millis(20)).await;
        assert!(logout.unwrap().is_none());
        let (welcome, status) = greet(&mut core.lock().unwrap());
        assert_eq!(welcome["machine"]["name"], "gpu-box");
        assert!(welcome["machine"].get("user").is_none());
        assert!(status.get("keepsRunningAfterLogout").is_none());
        drop(release);
        crate::test_paths::remove_after(core, directory);
    }

    #[tokio::test(start_paused = true)]
    async fn the_first_answer_is_in_the_first_status_and_a_changed_one_reaches_it_in_a_period() {
        let (core, directory) = open();
        let core = Arc::new(Mutex::new(core));
        let lingers = Arc::new(AtomicBool::new(false));
        let account = Account {
            user: Some("ana".to_owned()),
            keeps_running_after_logout: Some(false),
            ..Account::default()
        };
        let learned = learn_from(&core, None, move || account, LEARN_DEADLINE).await;
        assert!(learned.unwrap().is_none(), "no place, nothing to follow");
        let status = |core: &Shared| greet(&mut core.lock().unwrap()).1;
        assert_eq!(status(&core)["keepsRunningAfterLogout"], false);

        // The third read panics: no answer, like a system that gave none.
        let (reads, answer) = (Arc::new(AtomicUsize::new(0)), Arc::clone(&lingers));
        let read = Arc::new(move || {
            assert!(reads.fetch_add(1, Ordering::SeqCst) < 2, "the read failed");
            Some(answer.load(Ordering::SeqCst))
        });
        let logout = Logout {
            held: Some(false),
            read,
        };
        let period = Duration::from_secs(60);
        let following = tokio::spawn(follow(Arc::clone(&core), logout, period));
        let wait = period + Duration::from_secs(1);
        tokio::time::sleep(wait).await;
        assert_eq!(status(&core)["keepsRunningAfterLogout"], false);
        lingers.store(true, Ordering::SeqCst);
        tokio::time::sleep(period).await;
        assert_eq!(status(&core)["keepsRunningAfterLogout"], true);
        tokio::time::sleep(period).await;
        assert!(status(&core).get("keepsRunningAfterLogout").is_none());
        following.abort();
        crate::test_paths::remove_after(core, directory);
    }
}
