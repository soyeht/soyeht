//! The wake lock through the engine's own dispatch, with a port that holds nothing.

mod work;

use super::*;
use crate::core_lock::Shared;
use crate::{hooks::Hooks, outbox, test_panes};
use serde_json::json;
use soyeht_protocol::{PowerPauseReason, Role};
use std::sync::{Arc, Mutex, mpsc};
use uuid::Uuid;

/// What the fake system has been asked and what it says.
#[derive(Default)]
struct System {
    held: bool,
    source: Option<Source>,
    refuse: Option<power::Error>,
    asked: Vec<bool>,
    /// Letting go ends when the test drops the other end.
    slow_release: Option<mpsc::Receiver<()>>,
}

struct Port(Arc<Mutex<System>>);

impl AwakePort for Port {
    fn apply(&mut self, hold: bool, _: Helper<'_>) -> std::result::Result<Applied, power::Error> {
        let slow = {
            let mut system = self.0.lock().unwrap();
            system.asked.push(hold);
            if hold {
                None
            } else {
                system.slow_release.take()
            }
        };
        if let Some(end) = slow {
            // Without the limit, a caller that waits for the system would hang and not fail.
            let _ = end.recv_timeout(std::time::Duration::from_secs(20));
        }
        let mut system = self.0.lock().unwrap();
        if hold && let Some(error) = system.refuse {
            return Err(error);
        }
        system.held = hold;
        Ok(Applied {
            held: hold,
            lid: if hold { Lid::Covered } else { Lid::Uncovered },
        })
    }

    fn source(&mut self) -> Source {
        self.0.lock().unwrap().source.unwrap_or(Source::MAINS)
    }
}

struct FakeSystem(Arc<Mutex<System>>);

impl Hooks for FakeSystem {
    fn keep_awake_port(&self) -> Option<Box<dyn AwakePort>> {
        Some(Box::new(Port(Arc::clone(&self.0))))
    }
}

type Apply = Box<dyn FnOnce(&mut Core) -> Result<Outcome> + Send>;

/// A request between its steps.
struct Begun {
    work: Box<dyn FnOnce() -> Apply + Send>,
    expire: Apply,
}

struct Rig {
    core: Core,
    directory: crate::test_paths::Folder,
    system: Arc<Mutex<System>>,
    connection: String,
    receiver: outbox::Receiver,
}

fn supervisor_ok(
    _: soyeht_ptyd::wire::Request,
) -> std::result::Result<soyeht_ptyd::wire::Response, soyeht_ptyd::Error> {
    Ok(soyeht_ptyd::wire::Response::Ok)
}

fn boot(
    directory: &std::path::Path,
    system: &Arc<Mutex<System>>,
) -> (Core, String, outbox::Receiver) {
    let mut core = Core::open_with(directory, Arc::new(FakeSystem(Arc::clone(system)))).unwrap();
    core.background = crate::offload::Background::inline();
    core.link_supervisor(Box::new(test_panes::Answering(supervisor_ok)));
    let (outbox, receiver) = outbox::channel();
    let connection = core.connect(true, true, outbox).unwrap();
    let hello = json!({"jsonrpc":"2.0","id":1,"method":"hello","params":{
        "client":"power-test","clientVersion":"1","protocolVersion":1}});
    core.dispatch(&connection, hello).unwrap();
    core.clients.get_mut(&connection).unwrap().events = true;
    (core, connection, receiver)
}

impl Rig {
    fn new() -> Self {
        let directory = std::env::temp_dir().join(format!("soyeht-power-{}", Uuid::new_v4()));
        std::fs::create_dir(&directory).unwrap();
        let system = Arc::new(Mutex::new(System::default()));
        let (core, connection, receiver) = boot(&directory, &system);
        Self {
            core,
            directory: crate::test_paths::Folder::new(directory),
            system,
            connection,
            receiver,
        }
    }

    fn restart(&mut self) {
        let connection = self.connection.clone();
        self.core.disconnect(&connection).unwrap();
        let (core, connection, receiver) = boot(&self.directory, &self.system);
        self.core = core;
        self.connection = connection;
        self.receiver = receiver;
    }

    fn call(&mut self, method: &str, mut params: Value) -> Result<Value> {
        if method == "settings.set" && params.get("idempotencyKey").is_none() {
            params["idempotencyKey"] = json!(Uuid::new_v4().to_string());
        }
        let request = json!({"jsonrpc":"2.0","id":1,"method":method,"params":params});
        let outcome = self.core.dispatch_inline(&self.connection, request)?;
        let Outcome::Reply(value) = outcome else {
            panic!("{method} did not reply with a value");
        };
        assert!(soyeht_protocol::validate::result(method, &value).is_ok());
        Ok(value)
    }

    fn set(&mut self, key: &str, value: Value) -> Result<Value> {
        self.call("settings.set", json!({"key": key, "value": value}))
    }

    fn status(&mut self) -> PowerStatus {
        let value = self.call("power.status", json!({})).unwrap();
        serde_json::from_value(value).unwrap()
    }

    /// What the watch does once, with nothing waiting for it.
    fn watch_once(&mut self) {
        let (turn, wish, floor, _) = plan(&mut self.core).unwrap();
        if let Some(pass) = pass(&turn, wish, floor).unwrap() {
            record(&mut self.core, &pass).unwrap();
        }
    }

    /// A `settings.set power.keepAwake` that has been asked and not yet run: the work that goes to
    /// the port, and the answer used when it is late.
    fn begin(&mut self, wish: bool) -> Begun {
        let request = json!({"jsonrpc":"2.0","id":1,"method":"settings.set","params":{
            "key":"power.keepAwake","value":wish,"idempotencyKey":Uuid::new_v4().to_string()}});
        let Outcome::Offload(offload) = self.core.dispatch(&self.connection, request).unwrap()
        else {
            panic!("settings.set did not offload");
        };
        let (_, work, expire) = offload.into_parts();
        Begun { work, expire }
    }

    fn setting(&mut self) -> bool {
        self.call("settings.get", json!({"key": "power.keepAwake"}))
            .unwrap()["value"]
            .as_bool()
            .unwrap()
    }

    fn on_battery(&mut self, percent: Option<u8>) {
        self.system.lock().unwrap().source = Some(Source {
            on_battery: true,
            percent,
        });
    }

    fn on_mains(&mut self) {
        self.system.lock().unwrap().source = None;
    }

    fn held(&self) -> bool {
        self.system.lock().unwrap().held
    }

    /// The notifications the connection has been sent since the last call, by name.
    fn notifications(&mut self) -> Vec<String> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        let wait = std::time::Duration::from_millis(20);
        let mut names = Vec::new();
        loop {
            let next =
                runtime.block_on(async { tokio::time::timeout(wait, self.receiver.next()).await });
            let Ok(Ok(Some(packet))) = next else {
                return names;
            };
            if let soyeht_protocol::frame::Frame::Json(bytes) = packet.frame {
                let message: Value = serde_json::from_slice(&bytes).unwrap();
                names.push(message["method"].as_str().unwrap_or("").to_owned());
            }
        }
    }

    /// How many times the connection was told the state changed since the last call.
    fn told_of_state(&mut self) -> usize {
        self.notifications()
            .iter()
            .filter(|name| *name == "power.changed")
            .count()
    }
}

#[test]
fn nothing_is_held_until_the_person_asks() {
    let mut rig = Rig::new();
    rig.watch_once();
    assert!(!rig.held());
    assert!(
        rig.system.lock().unwrap().asked.iter().all(|hold| !hold),
        "nothing but letting go is asked"
    );
    let status = rig.status();
    assert_eq!(status.state, PowerState::Off);
    assert!(!status.keep_awake);
}

#[test]
fn turning_it_on_holds_the_lock_and_stores_the_setting_and_off_lets_go() {
    let mut rig = Rig::new();
    rig.told_of_state();
    let reply = rig.set(setting::POWER_KEEP_AWAKE, json!(true)).unwrap();
    assert_eq!(reply, json!({"key": "power.keepAwake", "value": true}));
    assert!(rig.held());
    let status = rig.status();
    assert_eq!(status.state, PowerState::Held);
    assert!(status.keep_awake && status.lid_covered);
    assert_eq!(rig.told_of_state(), 1);

    let read = rig
        .call("settings.get", json!({"key": "power.keepAwake"}))
        .unwrap();
    assert_eq!(read["value"], json!(true));

    rig.set(setting::POWER_KEEP_AWAKE, json!(false)).unwrap();
    assert!(!rig.held());
    assert_eq!(rig.status().state, PowerState::Off);
}

#[test]
fn the_same_state_is_not_told_again() {
    let mut rig = Rig::new();
    rig.set(setting::POWER_KEEP_AWAKE, json!(true)).unwrap();
    rig.told_of_state();
    rig.watch_once();
    rig.watch_once();
    assert_eq!(rig.told_of_state(), 0);
}

#[test]
fn a_restarted_engine_holds_again_what_was_left_on() {
    let mut rig = Rig::new();
    rig.set(setting::POWER_KEEP_AWAKE, json!(true)).unwrap();
    rig.system.lock().unwrap().held = false;
    rig.restart();
    assert!(!rig.held(), "the new engine has not looked yet");
    rig.watch_once();
    assert!(rig.held());
    assert_eq!(rig.status().state, PowerState::Held);
}

#[test]
fn a_battery_at_the_floor_lets_go_and_mains_power_holds_again() {
    let mut rig = Rig::new();
    rig.set(setting::POWER_KEEP_AWAKE, json!(true)).unwrap();
    rig.on_battery(Some(45));
    rig.watch_once();
    assert!(rig.held());
    assert_eq!(rig.status().battery_percent, Some(45));

    rig.on_battery(Some(20));
    rig.told_of_state();
    rig.watch_once();
    assert!(!rig.held());
    let status = rig.status();
    assert_eq!(status.state, PowerState::Paused);
    assert_eq!(status.paused_reason, Some(PowerPauseReason::BatteryFloor));
    assert_eq!(status.battery_percent, Some(20));
    assert!(status.keep_awake, "the person's request stands");
    assert_eq!(rig.told_of_state(), 1);

    rig.on_mains();
    rig.watch_once();
    assert!(rig.held());
    let status = rig.status();
    assert_eq!(status.state, PowerState::Held);
    assert_eq!(status.battery_percent, None);
    assert_eq!(status.paused_reason, None);
}

#[test]
fn the_floor_the_person_picks_moves_the_line() {
    let mut rig = Rig::new();
    rig.set(setting::POWER_KEEP_AWAKE, json!(true)).unwrap();
    rig.on_battery(Some(25));
    rig.watch_once();
    assert!(rig.held(), "above the default floor of 20");
    rig.set(setting::POWER_BATTERY_FLOOR_PERCENT, json!(30))
        .unwrap();
    rig.watch_once();
    assert_eq!(rig.status().state, PowerState::Paused);
    rig.set(setting::POWER_BATTERY_FLOOR_PERCENT, json!(10))
        .unwrap();
    rig.watch_once();
    assert_eq!(rig.status().state, PowerState::Held);
}

#[test]
fn never_on_battery_holds_on_mains_power_only() {
    let mut rig = Rig::new();
    rig.set(setting::POWER_BATTERY_FLOOR_PERCENT, json!(100))
        .unwrap();
    rig.on_battery(Some(100));
    rig.set(setting::POWER_KEEP_AWAKE, json!(true)).unwrap();
    assert!(!rig.held());
    let status = rig.status();
    assert_eq!(status.state, PowerState::Paused);
    assert_eq!(status.paused_reason, Some(PowerPauseReason::BatteryOnly));
    rig.on_mains();
    rig.watch_once();
    assert!(rig.held());
}

#[test]
fn only_the_choices_of_the_contract_are_floors() {
    let mut rig = Rig::new();
    assert_eq!(
        rig.call(
            "settings.get",
            json!({"key": setting::POWER_BATTERY_FLOOR_PERCENT})
        )
        .unwrap()["value"],
        json!(20)
    );
    for refused in [json!(0), json!(25), json!(101), json!("20"), json!(true)] {
        assert!(
            rig.set(setting::POWER_BATTERY_FLOOR_PERCENT, refused.clone())
                .is_err(),
            "{refused}"
        );
    }
    for accepted in setting::POWER_BATTERY_FLOOR_PERCENT_CHOICES {
        rig.set(setting::POWER_BATTERY_FLOOR_PERCENT, json!(accepted))
            .unwrap();
    }
    assert!(rig.set(setting::POWER_KEEP_AWAKE, json!("yes")).is_err());
}

#[test]
fn a_refusal_is_told_and_tried_again() {
    let mut rig = Rig::new();
    rig.system.lock().unwrap().refuse = Some(power::Error::Refused);
    rig.set(setting::POWER_KEEP_AWAKE, json!(true)).unwrap();
    let status = rig.status();
    assert_eq!(status.state, PowerState::Failed);
    assert!(status.keep_awake, "the setting is kept");

    rig.system.lock().unwrap().refuse = None;
    rig.watch_once();
    assert_eq!(rig.status().state, PowerState::Held);
}

#[test]
fn a_system_that_cannot_hold_says_so() {
    let mut rig = Rig::new();
    rig.system.lock().unwrap().refuse = Some(power::Error::Unsupported);
    rig.set(setting::POWER_KEEP_AWAKE, json!(true)).unwrap();
    assert_eq!(rig.status().state, PowerState::Unsupported);
}

#[test]
fn an_agent_may_not_change_the_lock() {
    let mut rig = Rig::new();
    let (outbox, _receiver) = outbox::channel();
    let agent = rig.core.connect(true, true, outbox).unwrap();
    let client = rig.core.clients.get_mut(&agent).unwrap();
    client.scope = "pane:test".into();
    client.actor = Some(soyeht_protocol::Actor {
        role: Role::Agent,
        client: "test".into(),
        device_id: None,
        pane_id: None,
    });
    let request = json!({"jsonrpc":"2.0","id":1,"method":"settings.set","params":{
        "key":"power.keepAwake","value":true,"idempotencyKey":"agent"}});
    assert!(rig.core.dispatch_inline(&agent, request).is_err());
    assert!(!rig.held());
}

#[test]
fn what_a_pass_leaves_is_told_in_the_words_of_the_protocol() {
    let pass = |applied, want, source| Pass {
        number: 1,
        wish: Wish {
            keep_awake: true,
            only_while_working: false,
            agents: policy::Agents::Idle,
        },
        want,
        source,
        applied,
    };
    let held = Applied {
        held: true,
        lid: Lid::Uncovered,
    };
    let status = status_after(&pass(Ok(held), Want::Hold, Source::MAINS));
    assert_eq!(
        (status.state, status.lid_covered),
        (PowerState::Held, false)
    );
    let unapproved = Applied {
        held: true,
        lid: Lid::NeedsApproval,
    };
    let status = status_after(&pass(Ok(unapproved), Want::Hold, Source::MAINS));
    assert_eq!(
        (status.state, status.lid_covered),
        (PowerState::NeedsApproval, false),
        "the computer is held, and the lid waits for the approval"
    );
    let covered = Applied {
        held: true,
        lid: Lid::Covered,
    };
    let status = status_after(&pass(Ok(covered), Want::Hold, Source::MAINS));
    assert_eq!((status.state, status.lid_covered), (PowerState::Held, true));
    // Kept with no agent at work, covered or waiting for the approval: the time it is let go.
    for lid in [Lid::Covered, Lid::NeedsApproval] {
        let applied = Applied { held: true, lid };
        let mut lingering = pass(Ok(applied), Want::Hold, Source::MAINS);
        lingering.wish.only_while_working = true;
        lingering.wish.agents = policy::Agents::Lingering { until_ms: 60_000 };
        assert_eq!(
            status_after(&lingering).release_at.as_deref(),
            Some("1970-01-01T00:01:00.000Z")
        );
    }
    assert_eq!(
        status_after(&pass(Err(power::Error::Io), Want::Hold, Source::MAINS)).state,
        PowerState::Failed
    );
    let low = Source {
        on_battery: true,
        percent: Some(9),
    };
    let paused = status_after(&pass(
        Ok(Applied {
            held: false,
            lid: Lid::Uncovered,
        }),
        Want::Pause(PowerPauseReason::BatteryFloor),
        low,
    ));
    assert_eq!(paused.state, PowerState::Paused);
    assert_eq!(paused.battery_percent, Some(9));
}

/// The lock after the requests finish their steps in every order the server can run them.
#[test]
fn two_requests_that_finish_in_the_other_order_leave_the_lock_as_the_newest_wanted() {
    for newest in [false, true] {
        for (port_first, apply_first) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
            let mut rig = Rig::new();
            rig.told_of_state();
            let first = rig.begin(!newest);
            let second = rig.begin(newest);
            // Which of the two reaches the port first, and which answers first.
            let (first_apply, second_apply) = if port_first == 0 {
                let first_done = (first.work)();
                (first_done, (second.work)())
            } else {
                let second_done = (second.work)();
                ((first.work)(), second_done)
            };
            if apply_first == 0 {
                first_apply(&mut rig.core).unwrap();
                second_apply(&mut rig.core).unwrap();
            } else {
                second_apply(&mut rig.core).unwrap();
                first_apply(&mut rig.core).unwrap();
            }
            let expected = if newest {
                PowerState::Held
            } else {
                PowerState::Off
            };
            assert_eq!(rig.setting(), newest, "{newest} {port_first} {apply_first}");
            assert_eq!(rig.held(), newest, "{newest} {port_first} {apply_first}");
            let status = rig.status();
            assert_eq!((status.keep_awake, status.state), (newest, expected));
            assert_eq!(rig.told_of_state(), usize::from(newest));
        }
        // The overtaken pass finishing before the newer pass reaches the port must not kill it,
        // and still wakes the watch in case the newer pass fails.
        let mut rig = Rig::new();
        let first = rig.begin(!newest);
        let second = rig.begin(newest);
        (first.work)()(&mut rig.core).unwrap();
        let wake = Arc::clone(&rig.core.host.power.wake);
        assert!(runtime().block_on(async {
            tokio::time::timeout(Duration::from_millis(5), wake.notified())
                .await
                .is_ok()
        }));
        (second.work)()(&mut rig.core).unwrap();
        assert_eq!(rig.held(), newest);
        assert_eq!(rig.status().keep_awake, newest);
    }
}

#[test]
fn a_request_answered_late_still_has_its_setting_and_the_watch_brings_the_lock_to_it() {
    // The answer comes before the work reaches the port.
    let mut rig = Rig::new();
    let late = rig.begin(true);
    assert!(
        rig.setting(),
        "the setting is stored when the request arrives"
    );
    assert!(
        (late.expire)(&mut rig.core).is_ok(),
        "the request did what it asked"
    );
    let apply = (late.work)();
    assert!(apply(&mut rig.core).is_err(), "it was answered already");
    assert!(!rig.held(), "the late work did not reach the system");
    assert!(rig.system.lock().unwrap().asked.is_empty());
    rig.watch_once();
    assert!(rig.held());
    assert_eq!(rig.status().state, PowerState::Held);

    // Letting go that is late: the lock stays until the watch looks, and then it is let go.
    let late = rig.begin(false);
    assert!((late.expire)(&mut rig.core).is_ok());
    assert!(!rig.setting());
    assert!(rig.held(), "nothing has looked yet");
    let apply = (late.work)();
    assert!(apply(&mut rig.core).is_err());
    rig.watch_once();
    assert!(!rig.held());
    assert_eq!(rig.status().state, PowerState::Off);

    // The work was already holding the lock when the answer came.
    let late = rig.begin(true);
    let apply = (late.work)();
    assert!(rig.held());
    assert!((late.expire)(&mut rig.core).is_ok());
    assert!(apply(&mut rig.core).is_err());
    rig.watch_once();
    assert_eq!(rig.status().state, PowerState::Held);
}

#[test]
fn a_replayed_request_does_not_bring_back_the_wish_it_had() {
    let mut rig = Rig::new();
    let first = json!({"key":"power.keepAwake","value":true,"idempotencyKey":"first"});
    rig.call("settings.set", first.clone()).unwrap();
    rig.call(
        "settings.set",
        json!({"key":"power.keepAwake","value":false,"idempotencyKey":"second"}),
    )
    .unwrap();
    assert!(!rig.held());
    // The first request is sent again: its answer is the receipt, and nothing is stored.
    rig.call("settings.set", first).unwrap();
    assert!(!rig.setting());
    assert!(!rig.held(), "the lock follows the setting, not the replay");
    assert_eq!(rig.status().state, PowerState::Off);
    assert!(!rig.status().keep_awake);
    assert_eq!(
        rig.system.lock().unwrap().asked.last(),
        Some(&false),
        "the system was not asked to hold again"
    );
}

#[test]
fn a_pass_of_the_watch_between_a_request_and_its_turn_does_not_undo_the_request() {
    for wish in [false, true] {
        let mut rig = Rig::new();
        rig.set(setting::POWER_KEEP_AWAKE, json!(!wish)).unwrap();
        let request = rig.begin(wish);
        // The watch plans and runs its pass after the request has its number and before the
        // request's work has its turn on the port.
        let (turn, planned, floor, _) = plan(&mut rig.core).unwrap();
        assert_eq!(
            planned.keep_awake, wish,
            "the watch reads the wish the request stored"
        );
        let found = pass(&turn, planned, floor).unwrap().unwrap();
        let apply = (request.work)();
        apply(&mut rig.core).unwrap();
        // The request's own pass was overtaken without invalidating the watch's newer pass.
        assert_eq!(record(&mut rig.core, &found).unwrap(), Recorded::Done);
        assert_eq!(rig.setting(), wish);
        assert_eq!(rig.held(), wish);
        assert_eq!(rig.status().keep_awake, wish);
    }
}

#[test]
fn a_pass_of_the_watch_that_a_switch_overtook_is_not_recorded() {
    let mut rig = Rig::new();
    rig.set(setting::POWER_KEEP_AWAKE, json!(true)).unwrap();
    let (turn, wish, floor, _) = plan(&mut rig.core).unwrap();
    let found = pass(&turn, wish, floor).unwrap().unwrap();
    rig.set(setting::POWER_KEEP_AWAKE, json!(false)).unwrap();
    rig.told_of_state();
    assert_eq!(record(&mut rig.core, &found).unwrap(), Recorded::Dropped);
    assert_eq!(rig.told_of_state(), 0);
    let status = rig.status();
    assert_eq!((status.keep_awake, status.state), (false, PowerState::Off));
    assert!(!rig.held());
}

#[test]
fn a_failure_that_repeats_is_logged_once_and_again_when_its_kind_changes() {
    let mut rig = Rig::new();
    rig.system.lock().unwrap().refuse = Some(power::Error::Refused);
    rig.set(setting::POWER_KEEP_AWAKE, json!(true)).unwrap();
    let system = Arc::clone(&rig.system);
    let core = rig.core;
    let shared: Shared = Arc::new(Mutex::new(core));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let mut failures = Streak::once();
    let mut logged = |system_refuses: Option<power::Error>| {
        system.lock().unwrap().refuse = system_refuses;
        runtime.block_on(round(&shared, &mut failures)).to_log
    };
    let first = logged(Some(power::Error::Refused));
    assert!(first.is_some(), "the first failure is logged");
    assert_eq!(logged(Some(power::Error::Refused)), None);
    assert_eq!(logged(Some(power::Error::Refused)), None);
    assert!(
        logged(Some(power::Error::Io)).is_some_and(|kind| Some(&kind) != first.as_ref()),
        "a failure of another kind is logged"
    );
    assert_eq!(logged(None), None, "the recovery is not a failure");
    assert!(
        logged(Some(power::Error::Refused)).is_some(),
        "a failure after a recovery is a new one"
    );
}

/// A rig whose Core is shared the way the watch shares it, with a runtime to drive its steps.
struct Driven {
    system: Arc<Mutex<System>>,
    shared: Shared,
    runtime: tokio::runtime::Runtime,
    /// Kept so the data directory outlives the Core.
    _directory: crate::test_paths::Folder,
}

impl Rig {
    fn shared(self) -> Driven {
        Driven {
            system: self.system,
            shared: Arc::new(Mutex::new(self.core)),
            runtime: runtime(),
            _directory: self.directory,
        }
    }
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

#[test]
fn the_lock_is_let_go_when_the_engine_ends_and_nothing_holds_it_again_after() {
    let mut rig = Rig::new();
    rig.set(setting::POWER_KEEP_AWAKE, json!(true)).unwrap();
    assert!(rig.held());
    // A pass of the watch is in flight when the engine is asked to end.
    let (turn, wish, floor, _) = plan(&mut rig.core).unwrap();
    let Driven {
        system,
        shared,
        runtime,
        _directory,
    } = rig.shared();
    runtime.block_on(release(&shared));
    assert!(!system.lock().unwrap().held);
    assert!(
        pass(&turn, wish, floor).unwrap().is_none(),
        "the pass in flight was overtaken"
    );

    // The watch is detached: its next round, which still reads the setting as on, holds nothing
    // and says it is the last.
    let mut failures = Streak::once();
    let last = runtime.block_on(round(&shared, &mut failures));
    assert!(last.closed);
    // A request that arrives after is no use to the lock either.
    let asked = system.lock().unwrap().asked.clone();
    assert_eq!(asked.iter().filter(|hold| **hold).count(), 1, "{asked:?}");
    assert!(!system.lock().unwrap().held);
}

#[test]
fn the_end_of_the_engine_does_not_wait_for_a_system_that_is_slow_to_let_go() {
    let mut rig = Rig::new();
    rig.set(setting::POWER_KEEP_AWAKE, json!(true)).unwrap();
    let (letting_go, end) = mpsc::channel();
    rig.system.lock().unwrap().slow_release = Some(end);
    let shared: Shared = Arc::new(Mutex::new(rig.core));
    let runtime = runtime();
    // The system lets go only after this returned. No time is measured: a loaded machine can stall
    // any part of a test for longer than a limit that would still tell the two apart.
    runtime.block_on(release_within(
        &shared,
        std::time::Duration::from_millis(50),
    ));
    assert!(
        rig.system.lock().unwrap().held,
        "the end of the engine waited for the system to let go"
    );
    // Dropping the runtime waits for the blocked thread.
    drop(letting_go);
}

#[test]
fn a_store_that_cannot_be_read_does_not_end_the_watch_and_is_logged_once() {
    let mut rig = Rig::new();
    rig.set(setting::POWER_KEEP_AWAKE, json!(true)).unwrap();
    // A floor that is not a number, as a damaged store could give.
    let connection = rig.connection.clone();
    rig.core
        .store_setting(
            &connection,
            &json!({"idempotencyKey": Uuid::new_v4().to_string()}),
            setting::POWER_BATTERY_FLOOR_PERCENT,
            &json!("not a number"),
        )
        .unwrap();
    let Driven {
        system,
        shared,
        runtime,
        _directory,
    } = rig.shared();
    let mut failures = Streak::once();
    let first = runtime.block_on(round(&shared, &mut failures));
    assert!(first.to_log.is_some(), "the first failure is logged");
    assert!(!first.closed, "and the watch goes on");
    for _ in 0..2 {
        assert_eq!(runtime.block_on(round(&shared, &mut failures)).to_log, None);
    }
    // The store answers again: the lock is looked after as before.
    let connection = {
        let core = shared.lock().unwrap();
        core.clients.keys().next().cloned().unwrap()
    };
    shared
        .lock()
        .unwrap()
        .store_setting(
            &connection,
            &json!({"idempotencyKey": Uuid::new_v4().to_string()}),
            setting::POWER_BATTERY_FLOOR_PERCENT,
            &json!(20),
        )
        .unwrap();
    system.lock().unwrap().held = false;
    let healed = runtime.block_on(round(&shared, &mut failures));
    assert_eq!(healed.to_log, None);
    assert!(system.lock().unwrap().held);
}
