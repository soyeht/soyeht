use crate::{
    Effect, Event, Snapshot, State,
    testing::{cases, event, pane, strings, text, workspace},
};
use serde_json::{Value, json};
use soyeht_protocol::{ClientFocus, EventName};

/// Everything a step of the vector may say.
const STEP_KEYS: [&str; 14] = [
    "focus",
    "show",
    "close",
    "move",
    "to",
    "closeWorkspace",
    "reconnectWithout",
    "reconnect",
    "engineFocus",
    "ask",
    "answer",
    "selected",
    "shown",
    "remembered",
];

/// A client that has the workspaces and panes of the case and shows its first workspace.
fn connected(case: &Value) -> State {
    let mut state = State::default();
    state.apply(Event::Connected(Snapshot {
        workspaces: strings(&case["workspaces"])
            .iter()
            .map(|id| workspace(id))
            .collect(),
        panes: case["panes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|held| {
                pane(
                    text(&held["id"]),
                    text(&held["workspace"]),
                    text(&held["mode"]),
                )
            })
            .collect(),
        ..Snapshot::default()
    }));
    state
}

fn close(state: &mut State, pane_id: &str) {
    let workspace_id = state.pane(pane_id).unwrap().workspace_id.clone();
    state.apply(event(
        EventName::PaneClosed,
        json!({"paneId": pane_id, "workspaceId": workspace_id}),
    ));
}

fn carry_out(state: &mut State, step: &Value, name: &str) {
    let unknown: Vec<&String> = step
        .as_object()
        .unwrap()
        .keys()
        .filter(|key| !STEP_KEYS.contains(&key.as_str()))
        .collect();
    assert!(unknown.is_empty(), "{name}: unknown step keys {unknown:?}");
    if step["ask"] == true {
        let workspace_id = state.selected_workspace_id().unwrap();
        state.expect_open(1, &workspace_id);
    } else if let Some(pane_id) = step["answer"].as_str() {
        for effect in state.apply(Event::Opened {
            ticket: 1,
            pane_id: pane_id.to_owned(),
        }) {
            if let Effect::FocusPane(pane_id) = effect {
                state.focus_pane(&pane_id);
            }
        }
    } else if let Some(gone) = step["reconnect"].as_array() {
        let gone: Vec<&str> = gone.iter().map(text).collect();
        let snapshot = Snapshot {
            workspaces: state.workspaces().to_vec(),
            panes: state
                .panes()
                .iter()
                .filter(|held| !gone.contains(&held.pane_id.as_str()))
                .cloned()
                .collect(),
            focus: step["engineFocus"].as_str().map(|pane_id| ClientFocus {
                workspace_id: None,
                pane_id: Some(pane_id.to_owned()),
            }),
            ..Snapshot::default()
        };
        state.apply(Event::Connected(snapshot));
    } else if let Some(pane_id) = step["focus"].as_str() {
        state.focus_pane(pane_id);
    } else if let Some(workspace_id) = step["show"].as_str() {
        state.select_workspace(workspace_id);
    } else if let Some(pane_id) = step["close"].as_str() {
        close(state, pane_id);
    } else if let Some(pane_id) = step["move"].as_str() {
        let mut moved = state.pane(pane_id).unwrap().clone();
        moved.workspace_id = text(&step["to"]).to_owned();
        state.apply(event(EventName::PaneUpdated, json!({"pane": moved})));
    } else if let Some(workspace_id) = step["closeWorkspace"].as_str() {
        let held: Vec<String> = state
            .panes_of(workspace_id)
            .map(|pane| pane.pane_id.clone())
            .collect();
        for pane_id in held {
            close(state, &pane_id);
        }
        state.apply(event(
            EventName::WorkspaceClosed,
            json!({"workspaceId": workspace_id}),
        ));
    } else if let Some(workspace_id) = step["reconnectWithout"].as_str() {
        let snapshot = Snapshot {
            workspaces: state
                .workspaces()
                .iter()
                .filter(|held| held.workspace_id != workspace_id)
                .cloned()
                .collect(),
            panes: state
                .panes()
                .iter()
                .filter(|held| held.workspace_id != workspace_id)
                .cloned()
                .collect(),
            ..Snapshot::default()
        };
        state.apply(Event::Connected(snapshot));
    } else {
        panic!("{name}: a step that does nothing: {step}");
    }
}

#[test]
fn coming_back_to_a_workspace_focuses_the_pane_left_as_the_vector_says() {
    for case in cases("workspace-return", "cases") {
        let name = text(&case["name"]);
        let mut state = connected(&case);
        for (index, step) in case["steps"].as_array().unwrap().iter().enumerate() {
            carry_out(&mut state, step, name);
            // A `null` says there is none; a step without the key does not say.
            if let Some(selected) = step.get("selected") {
                assert_eq!(
                    state.focused_pane().map(|pane| pane.pane_id.as_str()),
                    selected.as_str(),
                    "{name}, step {index}"
                );
            }
            if let Some(shown) = step.get("shown") {
                assert_eq!(
                    state.selected_workspace_id().as_deref(),
                    shown.as_str(),
                    "{name}, step {index}"
                );
            }
            if !step["remembered"].is_null() {
                let mut remembered: Vec<String> = state.left_panes.keys().cloned().collect();
                remembered.sort();
                assert_eq!(
                    remembered,
                    strings(&step["remembered"]),
                    "{name}, step {index}"
                );
            }
        }
    }
}

#[test]
fn a_snapshot_forgets_what_it_no_longer_lists() {
    let case = json!({
        "workspaces": ["a", "b"],
        "panes": [
            {"id": "a1", "workspace": "a", "mode": "terminal"},
            {"id": "b1", "workspace": "b", "mode": "terminal"}
        ]
    });
    let mut state = connected(&case);
    state.select_workspace("b");
    assert_eq!(state.left_panes.len(), 2);
    state.apply(Event::Connected(Snapshot {
        workspaces: vec![workspace("b")],
        panes: vec![pane("b1", "b", "terminal")],
        ..Snapshot::default()
    }));
    assert_eq!(state.left_panes.keys().collect::<Vec<_>>(), ["b"]);
}

#[test]
fn a_task_load_failure_is_kept_until_asked_again_or_detail_arrives() {
    let mut state = State::default();
    state.apply(Event::TaskLoadFailed {
        workspace_id: "w".into(),
        task_id: "WS-1".into(),
        reason: "Could not load.".into(),
    });
    assert_eq!(
        state.task_load_failure("w", "WS-1"),
        Some("Could not load.")
    );
    state.forget_task_load_failure("w", "WS-1");
    assert_eq!(state.task_load_failure("w", "WS-1"), None);

    state.apply(Event::TaskLoadFailed {
        workspace_id: "w".into(),
        task_id: "WS-1".into(),
        reason: "Timed out.".into(),
    });
    let detail: soyeht_protocol::TaskShowResult = serde_json::from_value(json!({
        "task": {
            "taskId": "WS-1", "workspaceId": "w", "title": "Fix", "description": "D",
            "mustNotChange": "M", "state": "todo", "priority": "medium", "prContract": false,
            "createdAt": "now", "updatedAt": "now", "createdBy": "human",
            "version": 1, "phrase": "", "currentAttempt": 0, "dependencies": []
        },
        "subitems": [], "comments": [], "attempts": [], "history": []
    }))
    .unwrap();
    state.apply(Event::Task(crate::tasks::TaskUpdate::Detail(Box::new(
        detail,
    ))));
    assert_eq!(state.task_load_failure("w", "WS-1"), None);
}

#[test]
fn closed_editor_open_reply_is_ignored_and_missing_pane_never_focuses() {
    use crate::editor::EditorEvent;
    use soyeht_protocol::FileOpenResult;

    let mut state = crate::testing::connected(&[("t1", "terminal")]);
    state.editor_open("w", "src/a.rs", true);
    state.apply(event(
        EventName::PaneClosed,
        json!({"paneId": "e1", "workspaceId": "w"}),
    ));
    let file = json!({
        "fileId": "f1", "paneId": "e1", "workspaceId": "w", "path": "src/a.rs",
        "language": "rust", "revision": "1", "diskRevision": "1", "lineCount": 1,
        "byteCount": "1", "dirty": false, "conflicted": false, "watching": true
    });
    let opened: FileOpenResult = serde_json::from_value(json!({
        "file": file,
        "pane": crate::testing::pane_json("e1", "w", "editor"),
        "viewport": {
            "file": file, "source": "disk", "revision": "1",
            "fromLine": 1, "toLine": 1, "totalLines": 1, "hasMore": false, "lines": []
        }
    }))
    .unwrap();
    let effects = state.apply(Event::Editor(EditorEvent::Opened(Box::new(opened))));
    assert!(effects.is_empty());
    assert!(state.editors.file_of_pane("e1").is_none());
    assert_eq!(state.focus_answered("e1", Some(state.pending.moves)), None);
}
