use super::*;
use crate::{
    ports::StorePort,
    test_panes::{core_with_workspace, insert_terminal_pane, pane as test_pane},
    test_paths::remove_after,
};
use serde_json::json;
use soyeht_protocol::{PaneMode, Workspace};

fn save_layout(core: &mut crate::core::Core, key: &str, children: Value) {
    let mut workspace: Workspace = core.store.workspace("workspace").unwrap().unwrap();
    workspace.layout = json!({"version": CURRENT_VERSION, "mode": "custom", "tree": {"axis": "horizontal", "children": children}});
    StorePort::mutate(&mut core.store, "test", key, key, |tx| {
        tx.update_workspace(&workspace)?;
        Ok((json!({}), vec![]))
    })
    .unwrap();
}

#[test]
fn closing_layout_editor_tab_keeps_editor_area_while_another_editor_tab_is_open() {
    let (mut core, root) = core_with_workspace("workspace");
    let t1 = insert_terminal_pane(&mut core, &root, "shell", false);
    for id in ["e1", "e2"] {
        let stored = crate::model::StoredPane {
            pane: test_pane(id, "workspace", PaneMode::Editor, "/tmp"),
            closed: false,
            instance_key: id.into(),
            instance_id: None,
            supervisor_id: None,
            sequence_base: 0,
        };
        let screen = crate::screen::Screen::closed();
        core.panes
            .insert(id.into(), crate::model::RunningPane { stored, screen });
    }
    let remaining = [
        core.panes[&t1].stored.pane.clone(),
        core.panes["e2"].stored.pane.clone(),
    ];
    save_layout(
        &mut core,
        "l1",
        json!([{"weight": 2.0, "node": {"paneId": t1, "kind": "terminal"}}, {"weight": 1.0, "node": {"paneId": "e1", "kind": "editor"}}]),
    );
    let updated = core
        .workspace_after_closing_pane("workspace", "e1", None)
        .unwrap()
        .expect("layout must keep the editor slot");
    let env: WorkspacePaneLayoutEnvelope = serde_json::from_value(updated.layout.clone()).unwrap();
    assert_eq!(validate("workspace", &env, remaining.clone()), Ok(()));
    assert_eq!(
        updated.layout["tree"]["children"][1]["node"]["paneId"],
        "e2"
    );
    // If the layout already lists both tabs, closing one removes only that leaf (no duplicate).
    save_layout(
        &mut core,
        "l2",
        json!([{"weight": 1.0, "node": {"paneId": t1, "kind": "terminal"}}, {"weight": 1.0, "node": {"paneId": "e1", "kind": "editor"}}, {"weight": 1.0, "node": {"paneId": "e2", "kind": "editor"}}]),
    );
    let pruned = core
        .workspace_after_closing_pane("workspace", "e1", None)
        .unwrap()
        .unwrap();
    let pruned_env: WorkspacePaneLayoutEnvelope = serde_json::from_value(pruned.layout).unwrap();
    assert_eq!(validate("workspace", &pruned_env, remaining), Ok(()));
    remove_after(core, root);
}
