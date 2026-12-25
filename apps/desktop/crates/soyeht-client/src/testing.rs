//! Fixtures shared by the unit tests of this crate.

use crate::{
    Effect, Event, State,
    editor::{EditorEvent, EditorFile, Failure, Unsent},
};
use serde_json::{Value, json};
use soyeht_protocol::{AgentSession, Pane, Workspace, WorkspacePaneLayoutNode};

/// The lines a vector lists, or none.
pub fn texts(list: &Value) -> Vec<&str> {
    let lines = list.as_array().into_iter().flatten();
    lines.map(|line| line.as_str().unwrap()).collect()
}

pub fn workspace_json(id: &str) -> Value {
    json!({"workspaceId": id, "name": id, "path": "/work", "layout": {}})
}

pub fn pane_json(id: &str, workspace: &str, mode: &str) -> Value {
    json!({
        "paneId": id, "workspaceId": workspace, "name": id, "cwd": "/work", "mode": mode,
        "state": "idle", "source": "none", "confidence": 0.0, "phrase": "", "generation": 1,
        "cols": 80, "rows": 24, "record": false
    })
}

/// A state connected to an engine that lists workspace `w` with the panes `(id, mode)`.
pub fn connected(panes: &[(&str, &str)]) -> crate::State {
    let mut state = crate::State::default();
    state.apply(crate::Event::Connected(crate::Snapshot {
        workspaces: vec![workspace("w")],
        panes: panes.iter().map(|(id, mode)| pane(id, "w", mode)).collect(),
        ..crate::Snapshot::default()
    }));
    state
}

/// The tree of the layout that `effects` store.
pub fn stored_layout(effects: &[Effect]) -> Option<WorkspacePaneLayoutNode> {
    effects.iter().find_map(|effect| match effect {
        Effect::StoreLayout { layout, .. } => layout.tree.clone(),
        _ => None,
    })
}

pub fn workspace(id: &str) -> Workspace {
    serde_json::from_value(workspace_json(id)).unwrap()
}

pub fn pane(id: &str, workspace: &str, mode: &str) -> Pane {
    serde_json::from_value(pane_json(id, workspace, mode)).unwrap()
}

/// A terminal screen of `rows` by `cols` that `output` has been written to.
pub fn screen(rows: u16, cols: u16, output: &str) -> crate::screen::TerminalScreen {
    let mut screen = crate::screen::TerminalScreen::new(rows, cols);
    screen.feed(output.as_bytes());
    screen
}

/// The rows of the view of `screen`, without the blanks that end them.
pub fn rows(screen: &crate::screen::TerminalScreen) -> Vec<String> {
    let (rows, _) = screen.size();
    let runs = (0..rows).map(|row| screen.row_runs(row));
    runs.map(|runs| runs.iter().map(|run| run.text.as_str()).collect::<String>())
        .map(|row| row.trim_end().to_owned())
        .collect()
}

/// The listing of the folder `path`, as `project.tree.list` answers: each entry is a name and
/// whether it is a folder.
pub fn listing(path: &str, entries: &[(&str, bool)]) -> soyeht_protocol::ProjectTreeListResult {
    serde_json::from_value(json!({
        "workspaceId": "w", "path": path, "truncated": false,
        "entries": entries.iter().map(|(name, folder)| json!({
            "name": name,
            "path": if path.is_empty() { (*name).to_owned() } else { format!("{path}/{name}") },
            "kind": if *folder { "directory" } else { "file" },
            "ignored": false
        })).collect::<Vec<_>>()
    }))
    .unwrap()
}

/// The listing of the folder `path` under `parent`, as `folder.list` answers.
pub fn folders(
    path: &str,
    parent: Option<&str>,
    names: &[&str],
) -> soyeht_protocol::FolderListResult {
    soyeht_protocol::FolderListResult {
        path: path.to_owned(),
        parent: parent.map(str::to_owned),
        roots: None,
        folders: names.iter().map(|name| (*name).to_owned()).collect(),
        truncated: false,
    }
}

/// A file of `contracts/vectors`: the cases the Mac client and this one both pass.
pub fn vector(name: &str) -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../../contracts/vectors")
        .join(format!("{name}.json"));
    let text = std::fs::read_to_string(&path).unwrap();
    serde_json::from_str(&text).unwrap()
}

/// The harnesses a new-pane case lists, by name from its vector's catalogue.
pub fn case_harnesses(vector: &Value, case: &Value) -> Vec<soyeht_protocol::HarnessInfo> {
    strings(&case["harnesses"])
        .iter()
        .map(|name| serde_json::from_value(vector["catalogue"][name].clone()).unwrap())
        .collect()
}

/// The numbers of a vector's array of milliseconds.
pub fn millis(value: &Value) -> Vec<u128> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|wait| u128::from(wait.as_u64().unwrap()))
        .collect()
}

/// The cases listed under `key` in a file of `contracts/vectors`.
pub fn cases(file: &str, key: &str) -> Vec<Value> {
    let cases = vector(file)[key].as_array().unwrap().clone();
    assert!(!cases.is_empty(), "{file} has no cases of {key}");
    cases
}

/// The strings of a JSON array of strings.
pub fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|item| text(item).to_owned())
        .collect()
}

/// The text of a JSON string.
pub fn text(value: &Value) -> &str {
    value.as_str().unwrap()
}

/// A notification the engine sent, with the fields every event carries.
pub fn event(name: soyeht_protocol::EventName, mut params: Value) -> crate::Event {
    params["eventId"] = json!("9");
    params["at"] = json!("now");
    crate::Event::Notification { name, params }
}

/// A harness the engine lists, which can start or cannot.
pub fn harness(id: &str, available: bool) -> soyeht_protocol::HarnessInfo {
    serde_json::from_value(json!({
        "id": id, "name": id, "available": available, "capabilities": [],
        "options": [], "authMethods": [],
    }))
    .unwrap()
}

/// An agent session carrying `fields` besides the ones every session has.
pub fn agent_session(fields: Value) -> AgentSession {
    let mut session = json!({
        "harness": "claude", "version": "1", "fingerprint": "f", "options": [],
        "authMethods": [], "queue": [], "draft": false, "role": "worker",
    });
    for (key, field) in fields.as_object().into_iter().flatten() {
        session[key] = field.clone();
    }
    serde_json::from_value(session).unwrap()
}

/// An agent pane whose session carries `fields`.
pub fn agent_pane(id: &str, workspace: &str, fields: Value) -> Pane {
    let mut value = pane_json(id, workspace, "agent");
    value["agent"] = serde_json::to_value(agent_session(fields)).unwrap();
    serde_json::from_value(value).unwrap()
}

/// A state that lists workspace `w` with the agent pane `a`, whose session carries `session`.
pub fn state_with_agent(session: Value) -> crate::State {
    let mut state = crate::State::default();
    state.apply(crate::Event::Connected(crate::Snapshot {
        workspaces: vec![workspace("w")],
        panes: vec![agent_pane("a", "w", session)],
        ..crate::Snapshot::default()
    }));
    state
}

/// The phase of a switch that a shared vector names.
pub fn switch_phase(name: &str) -> crate::switch::Phase {
    match name {
        "switching" => crate::switch::Phase::Switching,
        "restarted" => crate::switch::Phase::Restarted,
        "failed" => crate::switch::Phase::Failed,
        other => panic!("unknown switch {other}"),
    }
}

/// An avatar of the library.
pub fn avatar(id: &str, name: &str) -> soyeht_protocol::Avatar {
    serde_json::from_value(json!({"avatarId": id, "name": name, "kind": "uploaded",
        "sourceHash": "0".repeat(64), "createdAt": "2026-12-05T10:00:00Z"}))
    .unwrap()
}

/// The binding of workspace `w` to the avatar `a1`, at `revision`, with no hearing and no voice.
pub fn binding(revision: &str, persona: &str) -> soyeht_protocol::AvatarBinding {
    serde_json::from_value(
        json!({"workspaceId": "w", "avatarId": "a1", "harness": "claude",
        "persona": persona, "revision": revision}),
    )
    .unwrap()
}

/// A path in the temporary directory for the test `name`, with nothing at it.
pub fn scratch(name: &str) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!("soyeht-client-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    path
}

/// The error of an engine that refuses a request with `kind`.
pub fn refused(kind: soyeht_protocol::ErrorKind) -> crate::Error {
    crate::Error::Remote(soyeht_protocol::RpcError {
        code: soyeht_protocol::error_code(&kind),
        message: "no".into(),
        data: soyeht_protocol::ErrorData {
            kind,
            detail: None,
            retry_after_sec: None,
            move_reason: None,
            side: None,
        },
    })
}

/// The engine's answer to the write that is on its way: `event`, a `Written` made by a test,
/// under the key that write carries.
pub(crate) fn answer(state: &mut State, mut event: Event) -> Vec<Effect> {
    if let Event::Editor(EditorEvent::Written { file_id, key, .. }) = &mut event
        && let Some((sent, _)) = state.editors.file(file_id).and_then(EditorFile::on_its_way)
    {
        sent.clone_into(key);
    }
    state.apply(event)
}

/// The write of `file_id` that is on its way does not come through, for `why`.
pub(crate) fn fail_write(state: &mut State, file_id: &str, why: Unsent) -> Vec<Effect> {
    let send = state
        .editors
        .file(file_id)
        .and_then(EditorFile::on_its_way)
        .map_or(0, |(_, send)| send);
    state.apply(Event::Editor(EditorEvent::Failed(Failure::Write {
        file_id: file_id.into(),
        send,
        why,
        reason: "The engine said no.".into(),
    })))
}
