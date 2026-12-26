use super::*;
use crate::{
    Event,
    snapshot::Snapshot,
    testing::{agent_pane, cases, pane, text, workspace},
};
use serde_json::{Value, json};

/// The cases of `contracts/vectors/pane-split.json` in the Web place (`web_place`) or out of it,
/// which the Mac passes too, each with the request this client makes to split its pane.
fn splits(web_place: bool) -> Vec<(Value, Command)> {
    let listed: Vec<_> = cases("pane-split", "cases")
        .into_iter()
        .filter(|case| (text(&case["place"]) == "web") == web_place)
        .map(|case| {
            let source = &case["pane"];
            let mut anchor = match source["harness"].as_str() {
                Some(harness) => agent_pane("a", "w", json!({"harness": harness})),
                None => pane("a", "w", text(&source["mode"])),
            };
            anchor.url = source["url"].as_str().map(str::to_owned);
            anchor.incognito = source["private"].as_bool();
            anchor.project_path = source["projectPath"].as_str().map(str::to_owned);
            let mut state = State::default();
            state.apply(Event::Connected(Snapshot {
                workspaces: vec![workspace("w")],
                panes: vec![anchor],
                ..Snapshot::default()
            }));
            let request = state.split_request("a", "w".into(), web_place, 7);
            (case, request)
        })
        .collect();
    assert!(!listed.is_empty());
    listed
}

/// A request as the shared cases say what opens.
fn opened(request: &Command) -> Value {
    match request {
        Command::CreateTerminal { harness: None, .. } => json!({"kind": "terminal"}),
        Command::CreateAgent { harness, .. } => json!({"kind": "agent", "harness": harness}),
        Command::OpenWeb { url, incognito, .. } => {
            json!({"kind": "web", "url": url, "private": incognito})
        }
        other => panic!("a split asked for {other:?}"),
    }
}

#[test]
fn a_split_is_made_like_the_pane_it_splits() {
    for (case, request) in splits(false) {
        assert_eq!(opened(&request), case["opens"], "{}", case["name"]);
        assert!(matches!(
            &request,
            Command::CreateTerminal { workspace_id, cwd, ticket: 7, .. }
            | Command::CreateAgent { workspace_id, cwd, ticket: 7, .. }
                if workspace_id == "w" && cwd.as_deref() == Some("/work")
        ));
    }
}

#[test]
fn a_split_in_the_web_place_opens_a_web_pane() {
    for (case, request) in splits(true) {
        assert_eq!(opened(&request), case["opens"], "{}", case["name"]);
        assert!(matches!(
            &request,
            Command::OpenWeb { workspace_id, ticket: 7, .. } if workspace_id == "w"
        ));
    }
}
