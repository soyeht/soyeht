//! How Codex is started in a terminal pane: everything it is given is an override of its
//! configuration for that launch.

use super::{CODEX, Start, Tools, WITHOUT_SERVER, report_without_server};
use crate::{
    agents::{hooks::session_hook_line, mcp::SERVER_NAME},
    errors::Result,
};
use soyeht_protocol::handshake::PANE_BINDING_ENV;
use std::path::Path;

/// The events of Codex's hooks that tell Soyeht the session and the state of its question dialog.
pub(super) const CODEX_HOOK_EVENTS: [&str; 5] = [
    "SessionStart",
    "PermissionRequest",
    "PostToolUse",
    "UserPromptSubmit",
    "Stop",
];

/// `-c` overrides one value of the configuration for this launch, and the hooks it gives are added
/// to the person's own (they are all run). Its hooks run only once the person has trusted them: the
/// first prompt of a session asks, once, and Codex keeps the answer. Its `SessionStart` runs when
/// the session's first prompt is sent.
pub(super) fn codex(data_directory: &Path, hooks: bool, tools: &Tools) -> Result<Start> {
    let mut args = match &tools.server {
        Some((server, server_args)) => {
            let overrides = codex_server(server, server_args, cfg!(windows));
            if overrides.is_none() {
                report_without_server(&WITHOUT_SERVER, "script_argument");
            }
            overrides.unwrap_or_default()
        }
        None => Vec::new(),
    };
    if hooks {
        let line = toml_string(&session_hook_line(data_directory, CODEX)?);
        args.extend(CODEX_HOOK_EVENTS.iter().flat_map(|event| {
            [
                "-c".to_owned(),
                format!("hooks.{event}=[{{hooks=[{{type=\"command\",command={line}}}]}}]"),
            ]
        }));
    }
    Ok(Start {
        args,
        ..Start::default()
    })
}

/// The Soyeht server as overrides of Codex's configuration, which join the person's own servers.
/// Codex gives a server an allowlist of its environment only, so `env_vars` names the binding.
/// A name of a table and a value for each key: the values are literal strings, which hold a
/// Windows path as it is and need no double quote.
///
/// Codex may be installed as a script on Windows (`windows`), and the start of a script with a
/// double quote, a percent sign or a line break in an argument is refused. Folders that bring one
/// (`C:\Users\O'Brien`) leave the server out (`None`), so the pane starts as it did without it.
pub(super) fn codex_server(command: &str, args: &[String], windows: bool) -> Option<Vec<String>> {
    let args: Vec<String> = args.iter().map(|arg| toml_literal(arg)).collect();
    let overrides: Vec<String> = [
        ("command", toml_literal(command)),
        ("args", format!("[{}]", args.join(","))),
        ("env_vars", format!("[{}]", toml_literal(PANE_BINDING_ENV))),
    ]
    .into_iter()
    .flat_map(|(key, value)| {
        [
            "-c".to_owned(),
            format!("mcp_servers.{SERVER_NAME}.{key}={value}"),
        ]
    })
    .collect();
    let refused = |word: &String| word.contains(['"', '%', '\r', '\n']);
    (!windows || !overrides.iter().any(refused)).then_some(overrides)
}

/// `text` as a TOML literal string, or as a basic one when it holds what a literal one cannot (a
/// single quote or a control character).
pub(super) fn toml_literal(text: &str) -> String {
    if text.contains(|character: char| character == '\'' || character.is_control()) {
        toml_string(text)
    } else {
        format!("'{text}'")
    }
}

/// `text` as a TOML basic string.
pub(super) fn toml_string(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('"');
    for character in text.chars() {
        match character {
            '\\' => quoted.push_str("\\\\"),
            '"' => quoted.push_str("\\\""),
            '\n' => quoted.push_str("\\n"),
            '\r' => quoted.push_str("\\r"),
            '\t' => quoted.push_str("\\t"),
            // The other control characters have no short escape in TOML.
            character if character.is_control() => {
                quoted.push_str(&format!("\\u{:04X}", u32::from(character)));
            }
            character => quoted.push(character),
        }
    }
    quoted.push('"');
    quoted
}
