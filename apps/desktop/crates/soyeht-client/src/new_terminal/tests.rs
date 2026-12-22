use super::*;
use crate::{Command, testing};
use serde_json::{Value, json};

#[test]
fn the_harnesses_offered_and_the_default_are_what_the_vector_says() {
    let vector = testing::vector("new-pane-terminal");
    let cases = vector["cases"].as_array().unwrap();
    assert!(cases.len() > 3, "the vector file lost its cases");
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let mut state = testing::connected(&[]);
        state.apply(crate::Event::Harnesses(testing::case_harnesses(
            &vector, case,
        )));
        state.preferences.preferred_harness = case["preferred"].as_str().map(str::to_owned);
        let ids: Vec<&str> = offered(state.harnesses())
            .into_iter()
            .map(|harness| harness.id.as_str())
            .collect();
        assert_eq!(json!(ids), case["offered"], "{name}");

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
fn a_terminal_with_a_harness_is_asked_for_in_its_workspaces_folder() {
    let state = testing::connected(&[]);
    assert_eq!(
        state.open_terminal_request("w".into(), Some("registry.zeta".into()), None, 7),
        Command::CreateTerminal {
            workspace_id: "w".into(),
            harness: Some("registry.zeta".into()),
            cwd: Some("/work".into()),
            ticket: 7,
        }
    );
}
