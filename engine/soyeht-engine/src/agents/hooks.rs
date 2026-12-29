//! Session-scoped harness hooks for experiment ground-truth labels. They go to the packaged
//! Claude Code adapter by its Soyeht id and to a Claude Code in a terminal pane; the
//! description of a workspace that its auto mode reads is `auto_mode`, which also reaches an
//! adapter registered under another id.
//!
//! The capability closes the convenient accidental-write path. It is not a
//! security boundary against another process running as the same OS user: the
//! configured hook arguments remain discoverable to a determined local peer.

use super::state::State;
use crate::{
    core::Core,
    errors::{self, Result},
};
use serde::Deserialize;
use serde_json::{Value, json};
use soyeht_protocol::{PaneState, Role, handshake::HOOK_TIMEOUT_SECONDS, method};
use std::path::Path;

pub(crate) const CLAUDE_HARNESS_ID: &str = "registry.claude-acp";
const HOOK_CLIENT: &str = "soyeht-hook";

#[derive(Debug, Clone, Copy, Deserialize)]
enum HookEvent {
    #[serde(rename = "UserPromptSubmit")]
    UserPromptSubmit,
    #[serde(rename = "PermissionRequest")]
    PermissionRequest,
    #[serde(rename = "PostToolUse")]
    PostToolUse,
    #[serde(rename = "PostToolUseFailure")]
    PostToolUseFailure,
    #[serde(rename = "Stop")]
    Stop,
}

impl HookEvent {
    fn state(self) -> PaneState {
        match self {
            Self::UserPromptSubmit | Self::PostToolUse | Self::PostToolUseFailure => {
                PaneState::Working
            }
            Self::PermissionRequest => PaneState::WaitingForYou,
            Self::Stop => PaneState::Idle,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct HookLabelParams {
    event: HookEvent,
    capability: String,
    #[serde(rename = "idempotencyKey")]
    _idempotency_key: String,
}

pub(crate) fn claude_hook_parameters(
    data_directory: &Path,
    state: &State,
    mut params: Value,
) -> Result<Value> {
    if state.launch.id != CLAUDE_HARNESS_ID {
        return Ok(params);
    }
    let settings = terminal_hook_settings(data_directory, &state.hook_binding)?;
    params["_meta"] = json!({"claudeCode":{"options":{"settings":settings}}});
    Ok(params)
}

pub(crate) fn terminal_hook_settings(
    data_directory: &Path,
    binding: &super::state::Binding,
) -> Result<Value> {
    let handler = hook_handler(data_directory, ["__experiment-hook", binding.expose()])?;
    let group = |handler: &Value| json!([{"hooks":[handler]}]);
    Ok(json!({
        "hooks":{
            "UserPromptSubmit":group(&handler),
            "PermissionRequest":group(&handler),
            "PostToolUse":group(&handler),
            "PostToolUseFailure":group(&handler),
            "Stop":group(&handler)
        }
    }))
}

/// The events the engine is told of in a Claude Code pane (contract 28, sections 5 and 7): the one
/// that shows its question dialog, the ones after which it is over, and the start of a tool or of a
/// subagent, which says it is at work again, a turn that goes on after its end included.
const DIALOG_EVENTS: [&str; 7] = [
    "PreToolUse",
    "SubagentStart",
    "PermissionRequest",
    "PostToolUse",
    "PostToolUseFailure",
    "Stop",
    "UserPromptSubmit",
];
/// What a turn that an API error ends runs, and no `Stop`. A release that does not know the event
/// shows a settings warning at its start, so it is written only for one known to have it.
const TURN_FAILURE_EVENT: &str = "StopFailure";

/// Adds to the hooks of a Claude Code in a terminal pane the one that says which session it is, at
/// its start and when the person resumes or clears it (`pane.view.bind`, contract 28), and the same
/// command on the events of its question dialog (`pane.view.ask`). The command speaks for the pane
/// by the binding in its environment, so a harness in an agent pane, which has none, does not get
/// it.
pub(crate) fn add_view_hooks(
    settings: &mut Value,
    data_directory: &Path,
    turn_failure: bool,
) -> Result<()> {
    let handler = hook_handler(data_directory, ["__session-hook", CLAUDE_HARNESS_ID])?;
    set_hook_event(
        settings,
        "SessionStart",
        json!([{"hooks":[handler.clone()]}]),
    )?;
    let failure = turn_failure.then_some(TURN_FAILURE_EVENT);
    for event in DIALOG_EVENTS.into_iter().chain(failure) {
        // The group of the event holds the hook of the experiment already; this one runs beside it.
        let group = settings
            .get_mut("hooks")
            .and_then(|hooks| hooks.get_mut(event))
            .and_then(|groups| groups.get_mut(0))
            .and_then(|first| first.get_mut("hooks"))
            .and_then(Value::as_array_mut);
        match group {
            Some(group) => group.push(handler.clone()),
            None => set_hook_event(settings, event, json!([{"hooks":[handler.clone()]}]))?,
        }
    }
    Ok(())
}

/// Sets the hooks of `event` in `settings`, making the `hooks` object when there is none (or it
/// is null). Settings
/// that are not an object, or whose `hooks` is not one, are refused: indexing into them would
/// panic.
fn set_hook_event(settings: &mut Value, event: &str, groups: Value) -> Result<()> {
    let entry = settings
        .as_object_mut()
        .ok_or_else(|| errors::internal("Hook settings are not an object"))?
        .entry("hooks")
        .or_insert(Value::Null);
    if entry.is_null() {
        *entry = json!({});
    }
    let hooks = entry
        .as_object_mut()
        .ok_or_else(|| errors::internal("Hook settings have hooks that are not an object"))?;
    hooks.insert(event.to_owned(), groups);
    Ok(())
}

/// The command line, as one text a harness's own shell runs, of the hook that says which session
/// `harness` is: `soyeht --data-dir DIRECTORY __session-hook HARNESS`. A harness whose hooks take
/// the command as one string (it has no argument list to give) uses this.
pub(crate) fn session_hook_line(data_directory: &Path, harness: &str) -> Result<String> {
    let executable = super::mcp::sibling_executable("soyeht")?;
    let parts = [
        path_text(&executable)?,
        "--data-dir".to_owned(),
        path_text(data_directory)?,
        "__session-hook".to_owned(),
        harness.to_owned(),
    ];
    Ok(parts
        .iter()
        .map(|part| quote(part))
        .collect::<Vec<_>>()
        .join(" "))
}

/// The command line with which a harness answers the message `label` from its own shell tool, up to
/// the answer: `soyeht message m:ID`. It names the program by its whole path, since a pane need not
/// have it on its `PATH`, and the data directory, since that shell may set what the program goes by.
pub(crate) fn answer_line(data_directory: &Path, label: &str) -> Result<String> {
    let word = |path: &Path| path_text(path).map(|text| word(&text, cfg!(windows)));
    let mut line = word(&super::mcp::sibling_executable("soyeht")?)?;
    if cfg!(windows) && line.starts_with('\'') {
        // PowerShell takes a quoted path for a text unless it is called.
        line.insert_str(0, "& ");
    }
    let directory = word(data_directory)?;
    Ok(format!("{line} --data-dir {directory} message {label}"))
}

/// `text` as one word for the shell a harness runs commands in, which on Windows is PowerShell: as
/// it is when no shell reads anything into it, else in single quotes.
fn word(text: &str, windows: bool) -> String {
    let marks: &[u8] = if windows { b"/._-:\\" } else { b"/._-" };
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || marks.contains(&byte);
    if text.bytes().all(plain) {
        return text.to_owned();
    }
    if !windows {
        return format!("'{}'", text.replace('\'', "'\\''"));
    }
    // PowerShell ends a quoted text at a curved quote too, and takes two of any for one.
    let quotes = ['\'', '\u{2018}', '\u{2019}', '\u{201a}', '\u{201b}'];
    let twice =
        |letter: char| std::iter::repeat_n(letter, 1 + usize::from(quotes.contains(&letter)));
    format!("'{}'", text.chars().flat_map(twice).collect::<String>())
}

/// `text` as one word of a command line, for the shell a hook runs through: single quotes on a
/// Unix system, double quotes on Windows.
fn quote(text: &str) -> String {
    if cfg!(windows) {
        format!("\"{}\"", text.replace('"', "\\\""))
    } else {
        format!("'{}'", text.replace('\'', "'\\''"))
    }
}

/// A command hook that runs `soyeht --data-dir DIRECTORY` with `command` after it.
fn hook_handler(data_directory: &Path, command: [&str; 2]) -> Result<Value> {
    let executable = super::mcp::sibling_executable("soyeht")?;
    Ok(json!({
        "type":"command",
        "command":path_text(&executable)?,
        "args":["--data-dir", path_text(data_directory)?, command[0], command[1]],
        "timeout":HOOK_TIMEOUT_SECONDS
    }))
}

fn path_text(path: &Path) -> Result<String> {
    path.to_str()
        .map(str::to_owned)
        .ok_or_else(|| errors::internal("Hook path must be UTF-8"))
}

impl Core {
    pub(crate) fn record_hook_event(&mut self, connection: &str, raw: &Value) -> Result<Value> {
        let params: HookLabelParams = serde_json::from_value(raw.clone())
            .map_err(|_| errors::invalid("Invalid experiment hook parameters"))?;
        // An exact transport retry may outlive this native session's capability.
        // Return its durable receipt before resolving the current capability: the
        // original label remains attributed to its original generation, and the
        // retry never records a second label against the replacement session.
        if let Some(result) =
            self.repeated_mutation(connection, method::PANE_EXPERIMENT_HOOK, raw)?
        {
            return Ok(result);
        }
        let client = self
            .clients
            .get(connection)
            .filter(|client| client.local)
            .and_then(|client| client.actor.as_ref())
            .filter(|actor| actor.role == Role::HumanLocal && actor.client == HOOK_CLIENT)
            .ok_or_else(|| {
                errors::forbidden_role("Experiment hook requires its local hook channel")
            })?;
        debug_assert_eq!(client.client, HOOK_CLIENT);

        let mut matched = self
            .agents
            .iter()
            .filter(|(_, running)| running.state.hook_binding.matches(&params.capability))
            .map(|(pane_id, running)| {
                (
                    pane_id.clone(),
                    running.state.launch.id.clone(),
                    running.state.hook_binding.sha256(),
                    false,
                )
            })
            .chain(
                self.terminal_harnesses
                    .iter()
                    .filter(|(_, session)| session.hook_binding.matches(&params.capability))
                    .map(|(pane_id, session)| {
                        (
                            pane_id.clone(),
                            session.harness.id().unwrap_or("").to_owned(),
                            session.hook_binding.sha256(),
                            true,
                        )
                    }),
            );
        let Some((pane_id, harness_id, credential_sha256, terminal)) = matched.next() else {
            return Err(errors::unauthorized("Unknown experiment hook capability"));
        };
        if matched.next().is_some() {
            return Err(errors::internal("Experiment hook capability is not unique"));
        }
        if harness_id != CLAUDE_HARNESS_ID {
            return Err(errors::unauthorized(
                "Experiment hook capability has no supported harness",
            ));
        }
        let pane = self
            .panes
            .get(&pane_id)
            .filter(|pane| !pane.stored.closed)
            .ok_or_else(|| errors::unauthorized("Experiment hook session is closed"))?;
        if terminal
            && self.terminal_harnesses.get(&pane_id).is_none_or(|session| {
                session.spawn.instance_key != pane.stored.instance_key
                    || session.spawn.generation != pane.stored.pane.generation
                    || pane.stored.instance_id.is_none()
            })
        {
            return Err(errors::unauthorized(
                "Experiment hook terminal session is no longer active",
            ));
        }
        let active_capture = pane
            .stored
            .pane
            .experiment_capture
            .as_ref()
            .is_some_and(|capture| capture.on && capture.failure.is_none())
            && if terminal {
                self.terminal_captures.contains_key(&pane_id)
            } else {
                self.agent_captures.contains_key(&pane_id)
            };
        if !active_capture {
            // Hooks are installed when the session opens so later consent can
            // begin recording without restarting the conversation. An inactive
            // capture is therefore an authenticated no-op, never a disk write.
            let result = json!({"recorded":false});
            return Ok(self
                .mutate(connection, method::PANE_EXPERIMENT_HOOK, raw, |_| {
                    Ok((result, Vec::new()))
                })?
                .result);
        }
        if terminal {
            self.record_terminal_hook_label(&pane_id, params.event.state(), credential_sha256)?;
        } else {
            self.record_agent_hook_label(&pane_id, params.event.state(), credential_sha256)?;
        }
        let result = json!({"recorded":true});
        Ok(self
            .mutate(connection, method::PANE_EXPERIMENT_HOOK, raw, |_| {
                Ok((result, Vec::new()))
            })?
            .result)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use soyeht_protocol::HarnessLaunch;

    #[test]
    fn a_path_is_one_word_for_the_shell_of_a_harness() {
        assert_eq!(word("/opt/a-b/soyeht", false), "/opt/a-b/soyeht");
        assert_eq!(word("/it's $1", false), "'/it'\\''s $1'");
        assert_eq!(word(r"C:\a-b\soyeht.exe", true), r"C:\a-b\soyeht.exe");
        assert_eq!(word(r"C:\it's $1", true), r"'C:\it''s $1'");
        for quote in ['\u{2018}', '\u{2019}', '\u{201a}', '\u{201b}'] {
            assert_eq!(
                word(&format!("O{quote}B"), true),
                format!("'O{quote}{quote}B'")
            );
        }
    }

    #[test]
    fn a_word_with_a_quote_in_it_stays_one_word_of_the_hook_line() {
        let line = quote("it's here");
        if cfg!(windows) {
            assert_eq!(line, "\"it's here\"");
        } else {
            assert_eq!(line, "'it'\\''s here'");
        }
        let hook = session_hook_line(Path::new("/data dir"), "registry.x").unwrap();
        assert!(hook.contains("/data dir") && hook.contains("__session-hook"));
    }

    pub(crate) fn state(id: &str) -> State {
        State::new(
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
        .unwrap()
    }

    #[test]
    fn the_view_hooks_go_beside_the_ones_settings_have_and_in_the_shape_it_has_none() {
        let own = json!({"type":"command","command":"/own"});
        // Whatever the settings hold of an event (nothing, no list, an empty list, a group with no
        // hooks, a list of hooks) is joined or replaced, never indexed into and never a panic.
        for (held, hooks) in [
            (json!({}), 1),
            (json!({"hooks":null}), 1),
            (json!({"hooks":{"PermissionRequest":null}}), 1),
            (json!({"hooks":{"PermissionRequest":[]}}), 1),
            (json!({"hooks":{"PermissionRequest":[{}]}}), 1),
            (
                json!({"hooks":{"PermissionRequest":[{"hooks":[own.clone()]}]}}),
                2,
            ),
        ] {
            let mut settings = held;
            add_view_hooks(&mut settings, Path::new("/data"), true).unwrap();
            let group = &settings["hooks"]["PermissionRequest"][0]["hooks"];
            assert_eq!(group.as_array().map(Vec::len), Some(hooks), "{settings}");
            // The start of a tool and of a subagent is told as well, to the pane's own hook.
            for event in ["SessionStart", "PreToolUse", "SubagentStart", "StopFailure"] {
                assert_eq!(
                    settings["hooks"][event][0]["hooks"][0]["args"][2], "__session-hook",
                    "{event}"
                );
            }
        }
    }

    #[test]
    fn view_hooks_are_refused_for_settings_they_cannot_be_put_in_not_panicked_at() {
        for mut settings in [json!(5), json!([]), json!({"hooks":5}), json!({"hooks":[]})] {
            assert!(add_view_hooks(&mut settings, Path::new("/data"), false).is_err());
        }
    }

    #[test]
    fn params_reject_claimed_provenance_instead_of_ignoring_it() {
        assert!(
            serde_json::from_value::<HookLabelParams>(json!({
                "event":"Stop",
                "capability":"secret",
                "idempotencyKey":"hook-1",
                "source":"hook"
            }))
            .is_err()
        );
    }

    #[test]
    fn claude_session_gets_exec_hooks_but_other_harnesses_do_not() {
        let claude = state(CLAUDE_HARNESS_ID);
        let params =
            claude_hook_parameters(Path::new("/profile"), &claude, json!({"cwd":"/tmp"})).unwrap();
        let hooks = &params["_meta"]["claudeCode"]["options"]["settings"]["hooks"];
        assert_eq!(hooks.as_object().unwrap().len(), 5);
        let handler = &hooks["Stop"][0]["hooks"][0];
        assert_eq!(handler["type"], "command");
        assert_eq!(handler["args"][3], claude.hook_binding.expose());
        assert!(params.to_string().contains(claude.hook_binding.expose()));
        assert!(
            !json!({"role":"user","content":"prompt"})
                .to_string()
                .contains(claude.hook_binding.expose())
        );

        let other = state("registry.codex-acp");
        let plain =
            claude_hook_parameters(Path::new("/profile"), &other, json!({"cwd":"/tmp"})).unwrap();
        assert!(plain.get("_meta").is_none());
    }

    #[test]
    fn hook_events_map_to_states_inside_the_engine() {
        for (event, expected) in [
            ("UserPromptSubmit", PaneState::Working),
            ("PermissionRequest", PaneState::WaitingForYou),
            ("PostToolUse", PaneState::Working),
            ("PostToolUseFailure", PaneState::Working),
            ("Stop", PaneState::Idle),
        ] {
            let parsed: HookLabelParams = serde_json::from_value(json!({
                "event":event,
                "capability":"secret",
                "idempotencyKey":"hook-1"
            }))
            .unwrap();
            assert_eq!(parsed.event.state(), expected);
        }
    }
}
