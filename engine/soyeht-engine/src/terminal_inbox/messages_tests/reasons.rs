//! The reasons of every message that waits, not only of the first.

use super::*;

#[test]
fn reason_changed_updates_later_queued_messages() {
    let mut rig = WireRig::new();
    let (_written, _) = rig.link_fake_terminal(usize::MAX);
    let front = rig.front.lock().unwrap().clone();
    set_harness(&mut rig, 1, front);
    let sender = rig.sender.clone();
    let (id1, id2) = (rig.sent(&sender, "first"), rig.sent(&sender, "second"));
    let reasons = |rig: &mut WireRig| -> Vec<_> {
        rig.message_events()
            .into_iter()
            .map(|e| {
                let m = &e["message"];
                (m["messageId"].clone(), m["reason"].clone())
            })
            .collect()
    };
    let pair = |a, b| vec![(json!(id1), json!(a)), (json!(id2), json!(b))];
    assert_eq!(reasons(&mut rig), pair("by_hand", "by_hand"));

    set_reporting_second(&mut rig, "working");
    rig.message_events();
    reason_changed(&rig.core, "Reviews-pane");
    assert_eq!(reasons(&mut rig), pair("busy", "behind"));

    rig.pane_mut().terminal_harness = None;
    reason_changed(&rig.core, "Reviews-pane");
    assert_eq!(reasons(&mut rig), pair("not_running", "not_running"));

    // Several that one commit changed: each is told, and then the whole queue once.
    let queued = terminal_messages::queued(&rig.core.store, "Reviews-pane").unwrap();
    let ids: Vec<_> = queued.into_iter().map(|it| it.accepted.id).collect();
    on_ended(&mut rig.core, &ids);
    assert_eq!(reasons(&mut rig).len(), 2 + 2);
    rig.finish();
}
