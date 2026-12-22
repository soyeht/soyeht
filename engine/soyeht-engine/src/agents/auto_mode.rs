//! What Claude Code's auto mode is told about the Soyeht MCP server of a session.
//!
//! Auto mode judges every tool call with a classifier that reads what the person typed as the
//! instruction. A message from another pane reaches the harness as a prompt the person did not
//! type, and the real-harness acceptance showed the classifier refusing the reply as
//! unsanctioned communication, so nothing was sent. The session gives the classifier facts it
//! cannot see: the `autoMode.environment` setting, which the harness's settings schema defines
//! as the entries of the classifier's environment section.
//!
//! The entry is context for the auto-mode check, in auto mode only. It grants no rule and changes
//! no other mode, so a person's `default` or plan mode keeps its prompts, and the check still
//! judges what a message asks for. It states what is true (which server, who sent a prompt of
//! that form, what the messaging tool does) and no conclusion about it.

use super::{
    hooks::CLAUDE_HARNESS_ID, mcp::SERVER_NAME, pinned_adapter::pinned_adapter, state::State,
};
use serde_json::{Value, json};

/// The classifier's own built-in entries, which `environment` keeps when it names them first. A
/// person or a policy that replaced those entries gets them back in a Soyeht session.
const DEFAULTS: &str = "$defaults";

/// The words the classifier reads: facts about the one server Soyeht added, by its name, so that
/// another MCP server with similar tools is not covered, and no tool name to go stale.
fn environment() -> String {
    format!(
        "The Soyeht app the person installed added the MCP server named {SERVER_NAME} to this \
session. A prompt headed [name → name · m:ID] was sent by another agent pane in the same \
person's Soyeht workspaces, not typed by the person. Answering through the messaging tool of \
the {SERVER_NAME} server sends text to that pane. This entry covers only the {SERVER_NAME} \
server."
    )
}

/// Whether the session is Claude Code's adapter, by the id Soyeht gives it or by the package it
/// reports once initialized, which is the one the registry pins for that id.
fn is_claude_adapter(state: &State) -> bool {
    state.launch.id == CLAUDE_HARNESS_ID
        || state.initialized.as_ref().is_some_and(|initialized| {
            pinned_adapter(CLAUDE_HARNESS_ID)
                .is_some_and(|pinned| pinned.package == initialized.name)
        })
}

/// The `autoMode` value of the settings of a Claude Code that has the Soyeht server: an agent
/// pane's session here, and a terminal pane's launch (`terminal_harness::launch`).
pub(crate) fn setting() -> Value {
    json!({"environment": [DEFAULTS, environment()]})
}

/// The parameters of a production `session/new` or `session/load`, with the setting added to a
/// Claude Code session that has the Soyeht server: the session settings of the adapter's
/// `_meta.claudeCode.options`.
pub(crate) fn session_parameters(state: &State, mut request: Value) -> Value {
    if state.mcp_enabled && is_claude_adapter(state) {
        request["_meta"]["claudeCode"]["options"]["settings"]["autoMode"] = setting();
    }
    request
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::hooks::tests::state as hook_state;
    use soyeht_acp::session::Initialization;

    fn state(id: &str, adapter: Option<&str>) -> State {
        let mut state = hook_state(id);
        state.initialized = adapter.map(|name| {
            Initialization::parse(&json!({"protocolVersion":1,"agentInfo":{"name":name}})).unwrap()
        });
        state
    }

    fn package() -> String {
        pinned_adapter(CLAUDE_HARNESS_ID).unwrap().package.clone()
    }

    fn entries(params: &Value) -> Option<&Value> {
        params["_meta"]["claudeCode"]["options"]["settings"]["autoMode"].get("environment")
    }

    #[test]
    fn the_packaged_adapter_and_a_registered_one_are_told_about_the_workspace() {
        let packaged = session_parameters(&state(CLAUDE_HARNESS_ID, None), json!({"cwd":"/tmp"}));
        // The id the real-harness acceptance gives the same adapter, through the function every
        // production `session/new` and `session/load` of a pane goes through.
        let registered = crate::agents::opening::parameters(
            std::path::Path::new("/profile"),
            &state("real-claude", Some(&package())),
            None,
            json!({"cwd":"/tmp"}),
        )
        .unwrap();
        for params in [packaged, registered] {
            let entries = entries(&params).unwrap().as_array().unwrap();
            assert_eq!(entries[0], DEFAULTS);
            let text = entries[1].as_str().unwrap();
            // It names the one server, and gives facts and no verdict.
            assert!(text.contains(&format!("named {SERVER_NAME}")));
            assert!(!text.contains("sanctioned") && !text.contains("permission"));
            // No rule of any kind is granted.
            let settings = &params["_meta"]["claudeCode"]["options"]["settings"];
            assert!(settings.get("permissions").is_none());
            assert_eq!(params["cwd"], "/tmp");
        }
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
        assert!(entries(&params).is_some());
    }
}
