use crate::{
    agents::registry, core::Core, dispatch::Outcome, errors, test_panes, test_paths::Folder,
};
use serde_json::{Value, json};
use soyeht_protocol::{ErrorKind, Role, method};
use soyeht_ptyd::wire::{Request, Response};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

const HARNESS: &str = "prepared-test";

/// A core with the workspace `workspace`, the harness [`HARNESS`] and a supervisor that starts
/// nothing, and how many starts that supervisor was asked for.
fn core_with_harness() -> (Core, Folder, Arc<AtomicUsize>) {
    let (mut core, directory) = test_panes::core_with_workspace("workspace");
    let harness = json!([{"id":HARNESS,"name":HARNESS,"command":std::env::current_exe().unwrap(),
        "args":[],"version":"1"}]);
    std::fs::write(directory.join("harnesses.json"), harness.to_string()).unwrap();
    let starts = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&starts);
    core.link_supervisor(Box::new(test_panes::Answering(move |request| {
        if matches!(request, Request::Spawn(_)) {
            count.fetch_add(1, Ordering::Relaxed);
        }
        Ok(Response::Ok)
    })));
    (core, Folder::new(directory), starts)
}

fn create_agent(key: &str) -> Value {
    json!({"jsonrpc":"2.0","id":1,"method":method::PANE_CREATE,"params":{
        "workspaceId":"workspace","mode":"agent","harness":HARNESS,"idempotencyKey":key}})
}

/// A preparation that passes its deadline fails the request, and what it made afterwards is
/// dropped: no pane, no process and no folder comes of either.
#[test]
fn a_late_preparation_leaves_nothing_behind() {
    let (mut core, directory, starts) = core_with_harness();
    let person = test_panes::connect_as(&mut core, Role::HumanLocal, None);
    let sessions = directory.join("sessions");
    let Ok(Outcome::Offload(offload)) = core.dispatch(&person, create_agent("late")) else {
        panic!("the harness was prepared under the lock")
    };
    let (_, work, expire) = offload.into_parts();

    let expired = expire(&mut core).err().expect("a refusal").to_string();
    let late = work()(&mut core);

    assert!(expired.contains("Harness start timed out"), "{expired}");
    assert!(late.is_err(), "the late preparation was used");
    assert!(core.panes.is_empty());
    assert_eq!(starts.load(Ordering::Relaxed), 0);
    assert!(!sessions.exists());
    // Nothing was wrong with the harness: asked again, it starts.
    core.dispatch_inline(&person, create_agent("again"))
        .unwrap();
    assert_eq!(core.panes.len(), 1);
    assert_eq!(starts.load(Ordering::Relaxed), 1);
    assert!(sessions.exists());
}

/// What a request names can change between its two passes, such as the default harness.
#[test]
fn a_harness_prepared_for_another_starts_nothing() {
    let (_core, directory, _) = core_with_harness();
    let prepared = registry::prepare(&directory, HARNESS).unwrap();

    let (launch, digest) = prepared.clone().of(HARNESS).unwrap();
    let refused = prepared.of("another").expect_err("a refusal");

    assert_eq!((launch.id.as_str(), digest.len()), (HARNESS, 64));
    assert_eq!(errors::kind(&refused), ErrorKind::HarnessUnavailable);
}
