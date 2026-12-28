use super::*;
use crate::workbench::machines::testing;
use gpui::TestAppContext;

#[gpui::test]
fn newer_copy_replaces_timer_and_close_ends_it(cx: &mut TestAppContext) {
    let wb = testing::window(cx, false);
    let half = COPIED_FOR / 2;
    wb.update(cx, |this, cx| copy_link(this, "a".into(), cx));
    cx.executor().advance_clock(half);
    cx.run_until_parked();
    wb.update(cx, |this, cx| copy_link(this, "b".into(), cx));
    cx.executor()
        .advance_clock(half + Duration::from_millis(10));
    cx.run_until_parked();
    wb.read_with(cx, |this, _| assert!(this.pairing_ui.link_copied()));
    wb.update(cx, close);
    wb.read_with(cx, |this, _| assert!(!this.pairing_ui.link_copied()));
}
