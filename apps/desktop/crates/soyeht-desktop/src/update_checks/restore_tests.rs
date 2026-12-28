use crate::workbench::machines::testing;
use gpui::TestAppContext;
use std::fs;

#[gpui::test]
fn unreadable_preferences_leave_automatic_update_checks_off(cx: &mut TestAppContext) {
    let dir = std::env::temp_dir().join(format!("soyeht-upd-bad-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("client-preferences.json"), "{not json").unwrap();
    let workbench = testing::agent_window(cx);
    workbench.update(cx, |this, cx| {
        this.preferences = Some(dir.clone());
        this.start_update_checks(cx);
        assert!(!this.updates.enabled());
    });
    fs::remove_dir_all(dir).unwrap();
}
