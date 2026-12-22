use super::*;
use crate::{Command, State, testing};
use serde_json::{Value, json};

fn state_of(vector: &Value, case: &Value) -> State {
    let mut state = testing::connected(&[]);
    state.apply(crate::Event::Harnesses(testing::case_harnesses(
        vector, case,
    )));
    state
}

fn ids(harnesses: Vec<&HarnessInfo>) -> Value {
    json!(harnesses.iter().map(|h| h.id.as_str()).collect::<Vec<_>>())
}

#[test]
fn the_harnesses_offered_and_the_default_are_what_the_vector_says() {
    let vector = testing::vector("new-pane-terminal");
    let cases = vector["cases"].as_array().unwrap();
    assert!(cases.len() > 4, "the vector file lost its cases");
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let mut state = state_of(&vector, case);
        state.preferences.preferred_harness = case["preferred"].as_str().map(str::to_owned);
        assert_eq!(ids(offered(state.harnesses())), case["offered"], "{name}");

        // What "Terminal" opens when nothing was picked.
        let Command::CreateTerminal { harness, .. } =
            state.open_pane_request("w".into(), None, None, 1)
        else {
            panic!("{name}: the terminal entry opens a terminal");
        };
        assert_eq!(
            harness.unwrap_or_default(),
            case["default"].as_str().unwrap(),
            "{name}"
        );
    }
}

#[test]
fn a_terminal_is_not_created_while_the_vector_says_something_blocks_it() {
    let vector = testing::vector("new-pane-terminal");
    let cases = vector["blockers"].as_array().unwrap();
    assert!(cases.len() > 4, "the vector file lost its blockers");
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let state = state_of(&vector, case);
        let directory = case["directory"].as_str().unwrap();
        let chosen = case["chosen"].as_str().unwrap();
        let found = blocker(state.harnesses(), directory, chosen).map(|blocker| match blocker {
            Blocker::NoFolder => "noFolder",
            Blocker::TerminalHarnessUnavailable => "terminalHarnessUnavailable",
        });
        assert_eq!(found, case["blocker"].as_str(), "{name}");

        // The request follows the same rule; its folder is the workspace's, never an empty one.
        if !chosen.is_empty() && !directory.is_empty() {
            let request = state.open_harness_terminal_request("w".into(), chosen.into(), 1);
            assert_eq!(request.is_some(), found.is_none(), "{name}");
        }
    }
}

#[test]
fn a_harness_that_stops_being_ready_stays_listed_and_creates_nothing() {
    let vector = testing::vector("new-pane-terminal");
    let case = json!({"harnesses":["ready","found"]});
    let mut state = state_of(&vector, &case);
    let listed: Vec<String> = choices(state.harnesses(), &[])
        .into_iter()
        .map(|choice| choice.id)
        .collect();
    assert_eq!(listed, ["registry.alpha", "registry.zeta"]);

    let mut harnesses = testing::case_harnesses(&vector, &case);
    harnesses[0].available = false;
    state.apply(crate::Event::Harnesses(harnesses));
    let rows: Vec<(String, bool)> = choices(state.harnesses(), &listed)
        .into_iter()
        .map(|choice| (choice.title, choice.ready))
        .collect();
    assert_eq!(
        rows,
        [
            ("alpha".to_owned(), true),
            ("Zeta (not ready)".to_owned(), false)
        ]
    );
    assert_eq!(
        state.open_harness_terminal_request("w".into(), "registry.zeta".into(), 1),
        None
    );
}

#[test]
fn a_terminal_with_a_harness_is_asked_for_in_its_workspaces_folder() {
    let vector = testing::vector("new-pane-terminal");
    let state = state_of(&vector, &json!({"harnesses":["ready"]}));
    assert_eq!(
        state.open_harness_terminal_request("w".into(), "registry.zeta".into(), 7),
        Some(Command::CreateTerminal {
            workspace_id: "w".into(),
            harness: Some("registry.zeta".into()),
            cwd: Some("/work".into()),
            ticket: 7,
        })
    );
}
