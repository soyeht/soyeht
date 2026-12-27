//! Who holds a pane's size, what it goes back to, and what makes it go back.

use super::*;
use crate::{
    dispatch::Outcome,
    test_panes::{self, insert_terminal_pane},
};
use serde_json::json;
use soyeht_protocol::{ErrorKind, Role, event};
use soyeht_ptyd::wire::{Request, Response};
use std::sync::{Arc, Mutex};
use uuid::Uuid;

const PHONE: &str = "phone-1";
const TABLET: &str = "tablet-1";

struct Rig {
    core: Core,
    pane: String,
    local: String,
    /// What the computer is told: it hears every event.
    watcher: crate::outbox::Receiver,
    sizes: Arc<Mutex<Vec<(u16, u16)>>>,
    folder: crate::test_paths::Folder,
}

impl Rig {
    /// A terminal pane of 120 by 40 in a workspace, the computer, and two paired devices that are
    /// not connected.
    fn new() -> Self {
        let (mut core, directory) = test_panes::core_with_workspace("workspace");
        let sizes = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&sizes);
        core.link_supervisor(Box::new(test_panes::Answering(move |request| {
            if let Request::Resize { cols, rows, .. } = request {
                seen.lock().unwrap().push((cols, rows));
            }
            Ok(Response::Ok)
        })));
        let pane = insert_terminal_pane(&mut core, &directory, "shell", false);
        let saved = core.panes[&pane].stored.clone();
        StorePort::mutate(&mut core.store, "test", "pane", "seed-pane", |change| {
            crate::panes::persist_new_pane(change, &saved, None)?;
            Ok((json!({}), vec![]))
        })
        .unwrap();
        for (device, name) in [(PHONE, "Phone"), (TABLET, "Tablet")] {
            core.store
                .mutate("test", device, device, |change| {
                    change.open_pair_window(device, i64::MAX, 0)?;
                    change.consume_pair_window_and_insert_device(
                        device,
                        device,
                        &json!({"deviceId":device,"name":name,"fingerprint":"f","revoked":false}),
                        device.as_bytes(),
                        device.as_bytes(),
                    )?;
                    Ok((json!({}), vec![]))
                })
                .unwrap();
        }
        let (sender, watcher) = crate::outbox::channel();
        let computer = core.connect(true, true, sender).unwrap();
        let mut rig = Self {
            core,
            pane,
            local: computer,
            watcher,
            sizes,
            folder: crate::test_paths::Folder::new(directory),
        };
        rig.core.clients.get_mut(&rig.local).unwrap().events = true;
        let hello = json!({"jsonrpc":"2.0","id":1,"method":"hello","params":{
            "client":"test","clientVersion":"1","protocolVersion":1}});
        rig.core.dispatch(&rig.local, hello).unwrap();
        rig
    }

    /// The panes the computer was told changed since the last call.
    fn updated(&mut self) -> Vec<Value> {
        test_panes::notifications(&mut self.watcher)
            .into_iter()
            .filter(|(name, _)| name == event::PANE_UPDATED)
            .map(|(_, params)| params["pane"].clone())
            .collect()
    }

    /// The pane held at 48 by 22 by the phone, which is connected, and the computer.
    fn held() -> (Self, String, String) {
        let mut rig = Self::new();
        let phone = rig.connect(Role::HumanDevice, Some(PHONE));
        rig.claim(&phone, 48, 22).unwrap();
        let local = rig.local.clone();
        (rig, phone, local)
    }

    /// What the phone leaving changes of the pane: the panes it said changed, and the sizes told.
    fn leave(&mut self, phone: &str) -> (Vec<Value>, Vec<(u16, u16)>) {
        self.updated();
        let told = self.told();
        self.core.disconnect(phone).unwrap();
        let changed = self.updated();
        let after = self.told();
        assert_eq!(after.len(), told.len() + usize::from(!changed.is_empty()));
        (changed, after)
    }

    fn connect(&mut self, role: Role, device: Option<&str>) -> String {
        test_panes::connect_as(&mut self.core, role, device)
    }

    fn call(&mut self, connection: &str, method: &str, mut params: Value) -> Result<Value> {
        params["paneId"] = json!(self.pane);
        params["idempotencyKey"] = json!(Uuid::new_v4().to_string());
        let request = json!({"jsonrpc":"2.0","id":1,"method":method,"params":params});
        match self.core.dispatch_inline(connection, request)? {
            Outcome::Reply(value) => Ok(value),
            _ => panic!("the method answers at once"),
        }
    }

    fn claim(&mut self, connection: &str, cols: u32, rows: u32) -> Result<Value> {
        self.call(
            connection,
            method::PANE_SIZE_CLAIM,
            json!({"cols":cols,"rows":rows}),
        )
    }

    fn pane(&self) -> Pane {
        self.core.panes[&self.pane].stored.pane.clone()
    }

    fn size(&self) -> (u32, u32) {
        let pane = self.pane();
        (pane.cols, pane.rows)
    }

    /// The pane is the computer's again, at its own size, and the process was told so.
    fn assert_back(&self) {
        assert_eq!(self.size(), (120, 40));
        assert!(self.pane().sized_by.is_none());
        assert_eq!(self.told().last(), Some(&(120, 40)));
    }

    /// The sizes the supervisor was told, newest last.
    fn told(&self) -> Vec<(u16, u16)> {
        self.sizes.lock().unwrap().clone()
    }
}

/// The size an answer says.
fn answered(answer: &Value) -> (u64, u64) {
    (
        answer["cols"].as_u64().unwrap(),
        answer["rows"].as_u64().unwrap(),
    )
}

fn kind(error: errors::Error) -> ErrorKind {
    errors::kind(&error)
}

#[test]
fn a_paired_device_sizes_the_pane_and_the_engine_records_who_and_what_to_go_back_to() {
    let mut rig = Rig::new();
    let phone = rig.connect(Role::HumanDevice, Some(PHONE));
    let claimed = rig.claim(&phone, 48, 22).unwrap();
    assert_eq!(answered(&claimed), (48, 22));
    assert_eq!(rig.size(), (48, 22));
    let held = rig.pane().sized_by.unwrap();
    assert_eq!(
        (held.device_id.as_str(), held.name.as_str()),
        (PHONE, "Phone")
    );
    assert_eq!((held.cols, held.rows), (120, 40));
    assert_eq!(rig.told().last(), Some(&(48, 22)));
    // The same device asking again changes the size and keeps what the pane goes back to.
    rig.claim(&phone, 52, 24).unwrap();
    let held = rig.pane().sized_by.unwrap();
    assert_eq!((held.cols, held.rows), (120, 40));
    assert_eq!(rig.size(), (52, 24));
}

#[test]
fn only_a_paired_device_holds_the_size_and_a_second_one_waits_for_the_first() {
    let mut rig = Rig::new();
    let local = rig.local.clone();
    assert_eq!(
        kind(rig.claim(&local, 48, 22).unwrap_err()),
        ErrorKind::ForbiddenRole
    );
    let phone = rig.connect(Role::HumanDevice, Some(PHONE));
    let tablet = rig.connect(Role::HumanDevice, Some(TABLET));
    rig.claim(&phone, 48, 22).unwrap();
    assert_eq!(
        kind(rig.claim(&tablet, 80, 30).unwrap_err()),
        ErrorKind::PaneBusy
    );
    assert_eq!(rig.size(), (48, 22));
    for (cols, rows) in [(0, 22), (48, 1001)] {
        let error = rig.claim(&phone, cols, rows).unwrap_err();
        assert_eq!(kind(error), ErrorKind::InvalidParams);
    }
    // Once the first lets go, the second may have it.
    rig.call(&phone, method::PANE_SIZE_RELEASE, json!({}))
        .unwrap();
    rig.claim(&tablet, 80, 30).unwrap();
    assert_eq!(rig.pane().sized_by.unwrap().device_id, TABLET);
}

#[test]
fn letting_go_gives_the_size_back_and_asking_when_nobody_holds_it_changes_nothing() {
    let mut rig = Rig::new();
    let phone = rig.connect(Role::HumanDevice, Some(PHONE));
    let local = rig.local.clone();
    let idle = rig
        .call(&local, method::PANE_SIZE_RELEASE, json!({}))
        .unwrap();
    assert_eq!(answered(&idle), (120, 40));
    assert!(rig.told().is_empty());
    rig.claim(&phone, 48, 22).unwrap();
    // The person takes it back from the computer.
    let back = rig
        .call(&local, method::PANE_SIZE_RELEASE, json!({}))
        .unwrap();
    assert_eq!(answered(&back), (120, 40));
    rig.assert_back();
}

#[test]
fn a_resize_from_the_computer_is_the_size_to_go_back_to_while_a_device_holds_it() {
    let mut rig = Rig::new();
    let phone = rig.connect(Role::HumanDevice, Some(PHONE));
    rig.claim(&phone, 48, 22).unwrap();
    let local = rig.local.clone();
    let answer = rig
        .call(&local, method::PANE_RESIZE, json!({"cols":100,"rows":30}))
        .unwrap();
    assert_eq!(answered(&answer), (48, 22));
    assert_eq!(rig.size(), (48, 22));
    assert_eq!(rig.told().last(), Some(&(48, 22)));
    // The holder's own resize (a rotation) is the pane's size and leaves what it goes back to.
    rig.call(&phone, method::PANE_RESIZE, json!({"cols":30,"rows":40}))
        .unwrap();
    assert_eq!(rig.size(), (30, 40));
    rig.call(&local, method::PANE_SIZE_RELEASE, json!({}))
        .unwrap();
    assert_eq!(rig.size(), (100, 30));
}

#[test]
fn the_pane_goes_back_when_the_person_acts_on_the_computer_but_not_when_the_device_does() {
    let mut rig = Rig::new();
    let phone = rig.connect(Role::HumanDevice, Some(PHONE));
    let tablet = rig.connect(Role::HumanDevice, Some(TABLET));
    rig.claim(&phone, 48, 22).unwrap();
    let pane = rig.pane.clone();
    // What the holder does with the pane is not the person coming back.
    computer_acted(&mut rig.core, &phone, &pane);
    assert_eq!(rig.size(), (48, 22));
    // Another screen is: the pane is the person's to size.
    computer_acted(&mut rig.core, &tablet, &pane);
    rig.assert_back();
    rig.claim(&phone, 48, 22).unwrap();
    let local = rig.local.clone();
    computer_acted(&mut rig.core, &local, &pane);
    rig.assert_back();
}

#[test]
fn the_pane_goes_back_when_the_last_connection_of_the_device_closes() {
    let mut rig = Rig::new();
    let phone = rig.connect(Role::HumanDevice, Some(PHONE));
    let second = rig.connect(Role::HumanDevice, Some(PHONE));
    rig.claim(&phone, 48, 22).unwrap();
    rig.core.disconnect(&second).unwrap();
    assert_eq!(rig.size(), (48, 22));
    rig.core.disconnect(&phone).unwrap();
    rig.assert_back();
}

#[test]
fn a_closed_outbox_does_not_keep_a_pane_sized_by_a_departing_device() {
    let mut rig = Rig::new();
    let phone = rig.connect(Role::HumanDevice, Some(PHONE));
    let dead = rig.connect(Role::HumanDevice, Some(PHONE));
    rig.claim(&phone, 48, 22).unwrap();
    rig.core.clients[&dead]
        .outbox
        .close(crate::outbox::CloseReason::PeerClosed);
    rig.core.disconnect(&phone).unwrap();
    rig.assert_back();
}

#[test]
fn a_restart_leaves_no_pane_sized_by_a_device_that_is_not_there() {
    let mut rig = Rig::new();
    let phone = rig.connect(Role::HumanDevice, Some(PHONE));
    rig.claim(&phone, 48, 22).unwrap();
    // The claim is durable: the engine that is stopped leaves it in the store.
    let Rig { core, folder, .. } = rig;
    drop(core);
    let mut reopened = Core::open(&folder).unwrap();
    let pane = &reopened.panes["shell-pane"].stored.pane;
    assert!(pane.sized_by.is_none());
    assert_eq!((pane.cols, pane.rows), (120, 40));
    // And what a client that connects reads from the store says the same.
    let snapshot = reopened.store.snapshot().unwrap();
    let panes = snapshot
        .sections
        .iter()
        .find(|(name, _)| name == "panes")
        .unwrap();
    assert!(panes.1[0]["sizedBy"].is_null());
    drop(reopened);
}

#[test]
fn a_closed_pane_keeps_no_claim_and_a_device_that_leaves_changes_nothing_of_it() {
    let (mut rig, phone, local) = Rig::held();
    rig.call(&local, method::PANE_CLOSE, json!({})).unwrap();
    assert!(rig.pane().sized_by.is_none());
    // No pane.updated for a pane that is gone, and no size sent for its process.
    let (changed, told) = rig.leave(&phone);
    assert!(changed.is_empty());
    assert_eq!(told, rig.told());
    // The same when a workspace closes with the pane held.
    let (mut rig, phone, local) = Rig::held();
    let closed = json!({"jsonrpc":"2.0","id":1,"method":"workspace.close","params":{
        "workspaceId":"workspace","idempotencyKey":"close-workspace"}});
    rig.core.dispatch_inline(&local, closed).unwrap();
    assert!(rig.pane().sized_by.is_none());
    assert!(rig.leave(&phone).0.is_empty());
}

#[test]
fn focusing_the_pane_from_the_computer_takes_it_back_but_the_holder_focusing_does_not() {
    let (mut rig, phone, local) = Rig::held();
    rig.call(&phone, method::PANE_FOCUS, json!({})).unwrap();
    assert_eq!(rig.size(), (48, 22));
    rig.call(&local, method::PANE_FOCUS, json!({})).unwrap();
    rig.assert_back();
}

#[test]
fn taking_back_works_on_a_pane_a_move_fenced_but_a_new_claim_is_refused() {
    let (mut rig, phone, local) = Rig::held();
    rig.core
        .panes
        .get_mut(&rig.pane)
        .unwrap()
        .stored
        .pane
        .r#move = Some(soyeht_protocol::PaneMove {
        move_id: "move-1".into(),
        state: soyeht_protocol::MoveState::Committed,
        peer: serde_json::from_value(json!({"engineId":"engine-2","name":"Other"})).unwrap(),
        at: None,
        warnings: None,
    });
    rig.call(&local, method::PANE_SIZE_RELEASE, json!({}))
        .unwrap();
    assert!(rig.pane().sized_by.is_none());
    assert_eq!(
        kind(rig.claim(&phone, 48, 22).unwrap_err()),
        ErrorKind::PaneBusy
    );
}
