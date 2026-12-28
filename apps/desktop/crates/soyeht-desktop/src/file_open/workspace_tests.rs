use super::*;
use crate::workbench::machines::testing;
use serde_json::json;
use soyeht_client::Event;
use soyeht_protocol::Workspace;

#[gpui::test]
fn click_opens_nothing_once_another_workspace_is_in_view(cx: &mut gpui::TestAppContext) {
    let wb = testing::window(cx, true);
    let reference = Reference {
        path: "src/main.rs".into(),
        line: 2,
        column: None,
    };
    wb.update(cx, |this, cx| {
        let mut snap = testing::snapshot("terminal");
        let w2 =
            json!({"workspaceId": "w2", "name": "w2", "path": "/w2", "order": 1, "layout": null});
        snap.workspaces.push(testing::typed::<Workspace>(w2));
        testing::tell(this, vec![Event::Connected(snap)], cx);
        this.files_of("t", Default::default(), cx)
            .unwrap()
            .open(&reference);
        this.select_workspace("w2", cx);
    });
    cx.run_until_parked();
    wb.read_with(cx, |this, _| {
        assert_eq!(this.state.selected_workspace_id().as_deref(), Some("w2"));
        assert_ne!(this.destination, Destination::Editor);
    });
}
