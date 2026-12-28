use super::*;
use crate::ports::{
    call_supervisor,
    testing::{FakeSupervisor, MemoryStore},
};
use soyeht_protocol::ErrorKind;
use soyeht_ptyd::wire::Response;
use std::collections::VecDeque;

fn intent(supervisor: &str, instance: &str, operation_key: &str) -> InputIntent {
    InputIntent {
        fingerprint: "fingerprint".into(),
        operation_key: operation_key.into(),
        supervisor_id: supervisor.into(),
        instance_id: instance.into(),
    }
}

#[test]
fn input_rule_reserves_once_and_rejects_ambiguous_replacement() {
    let mut store = MemoryStore::default();
    let mut waiting = Vec::new();
    let (first, _) = resolve_intent(
        &mut store,
        &mut waiting,
        ("client", "key"),
        intent("supervisor-1", "instance-1", "operation-1"),
    )
    .unwrap();
    assert_eq!(first, "operation-1");
    let (repeated, _) = resolve_intent(
        &mut store,
        &mut waiting,
        ("client", "key"),
        intent("supervisor-1", "instance-1", "unused"),
    )
    .unwrap();
    assert_eq!(repeated, first);

    let error = resolve_intent(
        &mut store,
        &mut waiting,
        ("client", "key"),
        intent("supervisor-2", "instance-2", "unused"),
    )
    .unwrap_err();
    assert_eq!(errors::kind(&error), ErrorKind::ResyncRequired);
    // Only the first wrote: a retry finds the intent and records nothing.
    assert_eq!(store.input_writes, [(0, true)]);

    let mut supervisor = FakeSupervisor {
        responses: VecDeque::from([Ok(Response::Accepted { bytes: 4 })]),
        ..FakeSupervisor::default()
    };
    let response = call_supervisor(
        &mut supervisor,
        Request::Input {
            instance_id: "instance-1".into(),
            bytes: "SAFE".into(),
            operation_key: first,
            fingerprint: "fingerprint".into(),
        },
    )
    .unwrap();
    assert!(matches!(response, Response::Accepted { bytes: 4 }));
    assert_eq!(supervisor.requests.len(), 1);
}

#[test]
fn the_outcomes_that_wait_are_recorded_with_the_intent_of_the_next_input() {
    let mut store = MemoryStore::default();
    let mut waiting = vec![
        Waiting::for_test("a", "op-a", 0),
        Waiting::for_test("b", "op-b", 0),
    ];

    let (_, recorded) = resolve_intent(
        &mut store,
        &mut waiting,
        ("client", "c"),
        intent("supervisor", "instance", "op-c"),
    )
    .unwrap();

    // One write for the two outcomes and the new intent, and the supervisor may now forget
    // the operations whose outcome it carried.
    assert_eq!(store.input_writes, [(2, true)]);
    assert_eq!(recorded, ["op-a", "op-b"]);
    assert!(waiting.is_empty());

    // A retry of an input that is still waiting for its outcome finds its intent: no write,
    // and the outcomes that wait stay.
    let mut waiting = vec![Waiting::for_test("d", "op-d", 0)];
    let (found, recorded) = resolve_intent(
        &mut store,
        &mut waiting,
        ("client", "c"),
        intent("supervisor", "instance", "unused"),
    )
    .unwrap();
    assert_eq!(found, "op-c");
    assert!(recorded.is_empty());
    assert_eq!(waiting.len(), 1);
    assert_eq!(store.input_writes.len(), 1);
}
