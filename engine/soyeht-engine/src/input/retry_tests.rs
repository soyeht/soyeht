use super::*;
use crate::{
    supervisor_handle::tests::{core_with_stub, request},
    test_paths::remove_after,
};
use serde_json::json;
use soyeht_protocol::{PaneSizedBy, method};

#[test]
fn pane_input_retry_during_linger_returns_first_answer_after_close_and_does_not_steal_size() {
    let (mut core, root, ids, asked) = core_with_stub();
    let (connection, pane) = ids.split_once('|').unwrap();
    let typed = |id| {
        request(
            id,
            method::PANE_INPUT,
            json!({"paneId": pane, "bytes": "bHMK", "idempotencyKey": "retry-k"}),
        )
    };
    let Outcome::Reply(first) = core.dispatch_inline(connection, typed(2)).unwrap() else {
        panic!("pane.input did not reply");
    };
    assert_eq!(first["acceptedBytes"], 4);
    // A phone claims the pane size after the first input; a retry must not count as typing.
    let held: PaneSizedBy = serde_json::from_value(json!({
        "name": "Phone", "deviceId": "phone-1", "since": "2026-01-01T00:00:00Z", "cols": 120, "rows": 40
    }))
    .unwrap();
    core.panes.get_mut(pane).unwrap().stored.pane.sized_by = Some(held);
    let Outcome::Reply(retry_open) = core.dispatch_inline(connection, typed(3)).unwrap() else {
        panic!("retry did not reply");
    };
    assert_eq!(retry_open, first);
    assert!(core.panes[pane].stored.pane.sized_by.is_some());
    // Even after the pane closes, a retry during the linger window gets the first answer.
    core.panes.get_mut(pane).unwrap().stored.closed = true;
    let Outcome::Reply(retry_closed) = core.dispatch_inline(connection, typed(4)).unwrap() else {
        panic!("retry after close did not reply");
    };
    assert_eq!(retry_closed, first);
    assert_eq!(asked.lock().unwrap().len(), 1);
    remove_after(core, root);
}
