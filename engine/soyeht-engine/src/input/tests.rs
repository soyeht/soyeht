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

/// Sends a message whose writes get `answers`, in order, and gives its operation key and the keys
/// the supervisor was told to forget. With `late` the Enter is not answered in time.
fn keys_of_a_failed_message(
    answers: Vec<soyeht_ptyd::Result<Response>>,
    reached: Result<()>,
    late: bool,
) -> (String, Vec<String>) {
    let (mut core, root, ids) = crate::supervisor_handle::tests::open_core();
    core.background = crate::offload::Background::inline();
    let mut answers = VecDeque::from(answers);
    let forgotten = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = std::sync::Arc::clone(&forgotten);
    core.link_supervisor(Box::new(crate::test_panes::Answering(
        move |request| match request {
            Request::ConfirmInput { operation_key } => {
                seen.lock().unwrap().push(operation_key);
                Ok(Response::Ok)
            }
            Request::GuardedInput { .. } => answers.pop_front().unwrap_or(Ok(Response::Ok)),
            _ => Ok(Response::Ok),
        },
    )));
    let mut key = String::new();
    let message = core
        .begin_stored_message(
            ids.split_once('|').unwrap().1,
            PASTE,
            Some(7),
            |_, given| {
                key = given.to_owned();
                Ok(true)
            },
        )
        .unwrap()
        .unwrap();
    let outcome = message.type_then_check(
        PASTE.into(),
        "\r",
        [Box::new(|| {}), Box::new(|| {})],
        move |_, _| reached,
        |_, pasted| Ok(pasted.submit(|_| {})),
    );
    let Outcome::Offload(paste) = outcome else {
        panic!("the message was not written off the lock");
    };
    let ended = match paste.into_parts().1()(&mut core) {
        Ok(Outcome::Offload(enter)) => {
            let (_, work, timed_out) = enter.into_parts();
            if late {
                timed_out(&mut core)
            } else {
                work()(&mut core)
            }
        }
        ended => ended,
    };
    assert!(ended.is_err());
    crate::test_paths::remove_after(core, root);
    let keys = forgotten.lock().unwrap().clone();
    (key, keys)
}

const PASTE: &str = "\u{1b}[200~hello world\u{1b}[201~";

/// The supervisor holds a limited number of keys, and refuses every input past it.
#[test]
fn a_message_that_fails_leaves_no_key_behind() {
    let took = |bytes| Ok(Response::Accepted { bytes });
    let gone = || {
        Err(soyeht_ptyd::Error::Remote {
            kind: wire_kind::PROCESS_EXITED.into(),
            message: "gone".into(),
        })
    };
    let cases = [
        ("in the middle", vec![took(5), gone()], Ok(()), false),
        (
            "before its first byte",
            vec![took(0), gone()],
            Ok(()),
            false,
        ),
        (
            "at its Enter",
            vec![took(PASTE.len()), gone()],
            Ok(()),
            false,
        ),
        ("with a late Enter", vec![took(PASTE.len())], Ok(()), true),
        (
            "when it is noted",
            vec![took(PASTE.len())],
            Err(errors::internal("not noted")),
            false,
        ),
    ];
    for (failed, answers, reached, late) in cases {
        let (key, forgotten) = keys_of_a_failed_message(answers, reached, late);
        let times = forgotten.iter().filter(|one| **one == key).count();
        assert_eq!(times, 1, "{failed}: {forgotten:?}");
    }
}
