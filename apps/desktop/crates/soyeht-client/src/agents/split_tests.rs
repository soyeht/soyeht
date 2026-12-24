use super::*;
use crate::{
    Event,
    snapshot::Snapshot,
    testing::{agent_pane, pane, workspace},
};
use serde_json::json;

#[test]
fn a_split_is_made_like_the_pane_it_splits() {
    let mut state = State::default();
    state.apply(Event::Connected(Snapshot {
        workspaces: vec![workspace("w")],
        panes: vec![
            agent_pane("a", "w", json!({"harness": "claude"})),
            pane("t", "w", "terminal"),
        ],
        ..Snapshot::default()
    }));
    let split = |anchor: &str| state.split_request(anchor, "w".into(), false, 7);
    assert!(matches!(
        split("a"),
        Command::CreateAgent { harness, cwd, ticket: 7, .. }
            if harness == "claude" && cwd.as_deref() == Some("/work")
    ));
    let shell = Command::CreateTerminal {
        workspace_id: "w".into(),
        cwd: Some("/work".into()),
        harness: None,
        ticket: 7,
    };
    assert_eq!(split("t"), shell);
}

#[test]
fn a_split_in_the_web_place_opens_a_web_pane() {
    let mut page = pane("p", "w", "web");
    page.url = Some("https://example.test/page".into());
    page.incognito = Some(true);
    let mut file = pane("f", "w", "web");
    file.url = Some("http://127.0.0.1:4000/index.html".into());
    file.project_path = Some("index.html".into());
    let mut state = State::default();
    state.apply(Event::Connected(Snapshot {
        workspaces: vec![workspace("w")],
        panes: vec![page, file],
        ..Snapshot::default()
    }));
    let split = |anchor: &str| state.split_request(anchor, "w".into(), true, 8);
    assert_eq!(
        split("p"),
        Command::OpenWeb {
            workspace_id: "w".into(),
            url: Some("https://example.test/page".into()),
            incognito: true,
            ticket: 8,
        }
    );
    assert_eq!(
        split("f"),
        Command::OpenWeb {
            workspace_id: "w".into(),
            url: None,
            incognito: false,
            ticket: 8,
        }
    );
}
