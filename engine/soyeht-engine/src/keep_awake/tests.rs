//! The wake lock through the engine's own dispatch, with a port that holds nothing.

use super::*;
use crate::{hooks::Hooks, outbox, test_panes};
use serde_json::json;
use soyeht_protocol::{PowerPauseReason, Role};
use std::sync::{Arc, Mutex};
use uuid::Uuid;

/// What the fake system has been asked and what it says.
#[derive(Default)]
struct System {
    held: bool,
    source: Option<Source>,
    refuse: Option<power::Error>,
    asked: Vec<bool>,
}

struct Port(Arc<Mutex<System>>);

impl AwakePort for Port {
    fn apply(&mut self, hold: bool, _: Helper<'_>) -> std::result::Result<Applied, power::Error> {
        let mut system = self.0.lock().unwrap();
        system.asked.push(hold);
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
        if method == "settings.set" {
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
        if let Some(planned) = plan(&self.core).unwrap() {
            let pass = pass(&planned.port, planned.wish, planned.floor, &planned.socket).unwrap();
            record(&mut self.core, &pass).unwrap();
        }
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
    assert!(rig.system.lock().unwrap().asked.is_empty());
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
        wish: true,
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
