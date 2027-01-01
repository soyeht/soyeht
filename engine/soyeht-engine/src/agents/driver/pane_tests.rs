//! Agent steps on a pane that has no running state behind its id.

use super::Phase;
use crate::{errors, test_panes};
use serde_json::json;
use soyeht_acp::session::Initialization;
use soyeht_protocol::{ErrorKind, PaneState, method};

#[test]
fn a_sign_in_that_has_ended_is_taken_before_another_is_started() {
    let (mut core, directory) = test_panes::core_with_agent(&[]);
    let (connection, _rx) = test_panes::handshaken_connection(&mut core);
    let login_id = test_panes::insert_terminal_pane(&mut core, &directory, "login", false);
    let login = &mut core.panes.get_mut(&login_id).unwrap().stored.pane;
    login.state = PaneState::Dead;
    login.exit_code = Some(0);
    let agent = core.agents.get_mut("agent").unwrap();
    agent.state.phase = Phase::NeedsLogin;
    agent.state.auth_required = true;
    agent.state.login_pane_id = Some(login_id.clone());
    agent.state.initialized = Some(
        Initialization::parse(&json!({
            "protocolVersion": 1,
            "authMethods": [{"id": "login", "name": "Login"}]
        }))
        .unwrap(),
    );
    let params = json!({"paneId": "agent", "idempotencyKey": "auth-after-finish"});
    let Err(error) = core.agent_auth(&connection, method::PANE_AUTH_START, &params) else {
        panic!("expected sign-in start to reject after completed sign-in");
    };
    assert_eq!(errors::kind(&error), ErrorKind::InvalidParams);
    let state = core.agent_state("agent").unwrap();
    assert_eq!(state.phase, Phase::RestartAfterProbe);
    assert!(!state.auth_required);
    assert!(state.login_pane_id.is_none());
    assert_eq!(
        state.unconfirmed_login_pane_id.as_deref(),
        Some(login_id.as_str())
    );
    crate::test_paths::remove_after(core, directory);
}

/// A pane id that does not exist fails the log decode with a typed error, where the panes map
/// once indexed and panicked.
#[test]
fn decoding_the_log_of_a_missing_pane_fails_with_an_error() {
    let (mut core, directory) = test_panes::core_with_workspace("workspace");
    let error = core.decode_agent_log("missing").err();
    assert!(error.is_some_and(|error| errors::kind(&error) == ErrorKind::InternalError));
    crate::test_paths::remove_after(core, directory);
}

/// An agent whose pane row went away fails its poll with a typed error instead of panicking.
#[test]
fn polling_an_agent_whose_pane_row_went_away_fails_with_an_error() {
    let (mut core, directory) = test_panes::core_with_workspace("workspace");
    test_panes::insert_agent_pane(&mut core, &directory, "agent-pane", "workspace");
    assert!(core.panes.remove("agent-pane").is_some());
    let error = core.poll_agent("agent-pane").err();
    assert!(error.is_some_and(|error| errors::kind(&error) == ErrorKind::InternalError));
    crate::test_paths::remove_after(core, directory);
}
