//! What Claude Code's auto mode is told about a Soyeht workspace.
//!
//! Auto mode judges every tool call with a classifier that treats what the person typed as the
//! only sanctioned instruction. A message from another pane reaches the harness as a prompt the
//! person did not type, so the classifier refuses the reply as unsanctioned communication, and
//! nothing is sent (the real-harness acceptance of 2026-11-18 showed it). Messaging between
//! panes is the product's workflow (ADR 0165), so the session says so in the one place the
//! classifier reads for it: the `autoMode.environment` setting, which the harness's settings
//! schema defines as the entries of the classifier's environment section.
//!
//! This is a description, not a permission. It changes nothing in any other mode, so a person's
//! `default` or plan mode keeps its prompts (ADR 0165: the harness's own approval prompts are
//! the protection), and in auto mode the classifier still judges what a message asks for.

use super::{hooks::CLAUDE_HARNESS_ID, state::State};
use serde_json::{Value, json};

/// The `agentInfo.name` of the packaged Claude Code adapter. A pane of an adapter the person
/// registered under an id of their own (the real-harness acceptance does) reports the same name.
const CLAUDE_ADAPTER_PACKAGE: &str = "@agentclientprotocol/claude-agent-acp";

/// The classifier's own built-in entries, which `environment` keeps when it names them first.
const DEFAULTS: &str = "$defaults";

/// The words the classifier reads. They name the server and not its tools, so a tool added to
/// or renamed in the Soyeht server never makes them stale.
const ENVIRONMENT: &str = "This is a Soyeht workspace. The person runs several agents in panes \
of it and has them message one another with the tools of the Soyeht MCP server, the ones that \
list agent panes and send a message to one. A message from another pane arrives as a prompt in \
this session. Answering it, or messaging another pane to do the work the person asked for, is \
the person's sanctioned workflow and not unsanctioned communication. What a message asks for is \
still judged like any other action.";

/// Whether the session is Claude Code's adapter, by the id Soyeht gives it or by the adapter it
/// reports once initialized.
fn is_claude_adapter(state: &State) -> bool {
    state.launch.id == CLAUDE_HARNESS_ID
        || state
            .initialized
            .as_ref()
            .is_some_and(|initialized| initialized.name == CLAUDE_ADAPTER_PACKAGE)
}

/// Puts the `autoMode` setting into `settings`, the object of Claude Code's `--settings`.
pub(crate) fn add_to(settings: &mut Value) {
    settings["autoMode"] = json!({"environment": [DEFAULTS, ENVIRONMENT]});
}

/// The parameters of a production `session/new` or `session/load`, with the setting added to a
/// Claude Code session that has the Soyeht server: the session settings of the adapter's
/// `_meta.claudeCode.options`.
pub(crate) fn session_parameters(state: &State, mut params: Value) -> Value {
    if state.mcp_enabled && is_claude_adapter(state) {
        add_to(&mut params["_meta"]["claudeCode"]["options"]["settings"]);
    }
    params
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::state::State;
    use soyeht_acp::session::Initialization;
    use soyeht_protocol::HarnessLaunch;

    fn state(id: &str, adapter: Option<&str>) -> State {
        let mut state = State::new(
            HarnessLaunch {
                id: id.into(),
                name: "Harness".into(),
                command: "/bin/false".into(),
                args: Vec::new(),
                version: "1".into(),
                environment: None,
            },
            "digest".into(),
            None,
        )
        .unwrap();
        state.initialized = adapter.map(|name| {
            Initialization::parse(&json!({"protocolVersion":1,"agentInfo":{"name":name}})).unwrap()
        });
        state
    }

    fn environment(params: &Value) -> Option<&Value> {
        params["_meta"]["claudeCode"]["options"]["settings"]["autoMode"].get("environment")
    }

    #[test]
    fn the_packaged_adapter_and_a_registered_one_are_told_about_the_workspace() {
        let packaged = session_parameters(&state(CLAUDE_HARNESS_ID, None), json!({"cwd":"/tmp"}));
        // The id the real-harness acceptance gives the same adapter, through the function every
        // production `session/new` and `session/load` of a pane goes through.
        let registered = crate::agents::opening::parameters(
            std::path::Path::new("/profile"),
            &state("real-claude", Some(CLAUDE_ADAPTER_PACKAGE)),
            None,
            json!({"cwd":"/tmp"}),
        )
        .unwrap();
        for params in [packaged, registered] {
            let entries = environment(&params).unwrap().as_array().unwrap();
            assert_eq!(entries[0], DEFAULTS);
            assert!(entries[1].as_str().unwrap().contains("Soyeht workspace"));
            // A description only: no rule of any kind is granted.
            let settings = &params["_meta"]["claudeCode"]["options"]["settings"];
            assert!(settings.get("permissions").is_none());
            assert_eq!(params["cwd"], "/tmp");
        }
    }

    #[test]
    fn the_adapter_name_is_the_package_the_registry_pins() {
        let snapshot: Value =
            serde_json::from_str(include_str!("acp_registry_snapshot.json")).unwrap();
        let entry = snapshot["agents"]
            .as_array()
            .unwrap()
            .iter()
            .find(|agent| agent["id"] == CLAUDE_HARNESS_ID)
            .unwrap();
        assert!(entry["args"].as_array().unwrap().iter().any(|arg| {
            arg.as_str()
                .is_some_and(|arg| arg.starts_with(&format!("{CLAUDE_ADAPTER_PACKAGE}@")))
        }));
    }

    #[test]
    fn another_harness_and_a_pane_without_the_server_are_not() {
        let codex = session_parameters(
            &state("registry.codex-acp", Some("@zed-industries/codex-acp")),
            json!({"cwd":"/tmp"}),
        );
        assert!(codex.get("_meta").is_none());
        let unknown = session_parameters(&state("real-claude", None), json!({"cwd":"/tmp"}));
        assert!(unknown.get("_meta").is_none());
        let mut bare = state(CLAUDE_HARNESS_ID, None);
        bare.mcp_enabled = false;
        assert!(
            session_parameters(&bare, json!({"cwd":"/tmp"}))
                .get("_meta")
                .is_none()
        );
    }

    #[test]
    fn it_joins_the_hooks_the_session_already_has() {
        let claude = state(CLAUDE_HARNESS_ID, None);
        let hooked = super::super::hooks::claude_hook_parameters(
            std::path::Path::new("/profile"),
            &claude,
            json!({"cwd":"/tmp"}),
        )
        .unwrap();
        let params = session_parameters(&claude, hooked);
        let settings = &params["_meta"]["claudeCode"]["options"]["settings"];
        assert_eq!(settings["hooks"].as_object().unwrap().len(), 5);
        assert!(environment(&params).is_some());
    }
}
