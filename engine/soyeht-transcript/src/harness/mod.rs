//! The harnesses whose record the engine can render, one file each.
//!
//! To add one: write `harness/<slug>.rs` with a `HARNESS` constant and a [`Decoder`], list it in
//! [`HARNESSES`], and put fixtures in `tests/fixtures/<slug>/` (a `<name>.jsonl` of synthetic
//! lines and the `<name>.expected.json` of the items it must give). `tests/fixtures.rs` runs every
//! fixture of every listed harness, so a decoder without fixtures fails.
//!
//! A harness with no record file (its conversation is in a server) is a [`Served`] one: one file,
//! one line in [`SERVED`], and `tests/fixtures/<slug>/<name>.json` of a synthetic listing and the
//! `<name>.expected.json` of the items it must give (`tests/served.rs`).

mod agy;
mod claude;
mod codex;
mod cursor;
mod gemini;
mod opencode;

use crate::{
    draft::{Decoder, PermissionChoice},
    listing::Listing,
    locate::is_session_id,
};
use soyeht_protocol::PermissionOptionKind;
use std::{
    io,
    path::{Path, PathBuf},
};

/// One harness's way of keeping a conversation.
pub struct Harness {
    /// The registry id of the harness, the one `Pane.terminalHarness.id` carries.
    pub id: &'static str,
    /// The name of the folder of its fixtures.
    pub slug: &'static str,
    /// The record of the session `session`, with `home` as the person's home folder: found by the
    /// exact name the harness gives it, never by the time it was written or by a title. The path is
    /// inside the folder the harness keeps its records in, or there is none (`Ok(None)`); a folder
    /// that cannot be read is an error, so the view says the record is unreadable.
    pub locate: fn(home: &Path, session: &str) -> io::Result<Option<PathBuf>>,
    /// A decoder that starts at the beginning of a record.
    pub decoder: fn() -> Box<dyn Decoder>,
    /// The harness's own question dialog, which the phone answers by typing into the pane.
    pub dialog: Dialog,
    /// What was seen of its input prompt, which `pane.view.say` types into.
    pub prompt: Prompt,
}

/// What was seen, in the program itself, of a harness's input prompt (ADR 0194). The engine does
/// not see the screen, so a fact that was not seen is false: the message is then typed in the
/// terminal.
pub struct Prompt {
    /// The prompt turns bracketed paste on, so the pasted text of a message presses no key.
    pub bracketed_paste: bool,
    /// The words the session-start hook gives (`source`) for the starts after which the harness
    /// was seen to wait at this prompt, past the screens that ask to trust a folder, to approve
    /// something or to sign in.
    pub ready_starts: &'static [&'static str],
    /// The release of the program the facts above were seen in; empty when none was. Another
    /// release is typed for all the same: the engine does not ask the program which one it is.
    pub seen_in: &'static str,
}

impl Prompt {
    /// A harness whose prompt the engine has not seen.
    pub const UNSEEN: Prompt = Prompt {
        bracketed_paste: false,
        ready_starts: &[],
        seen_in: "",
    };
}

/// One answer of a harness's question dialog, as the dialog takes it.
pub struct Answer {
    /// What is typed into the pane to choose it: a hotkey the dialog names or a digit of its list.
    pub keys: &'static str,
    pub label: &'static str,
    pub kind: PermissionOptionKind,
}

/// The question dialog of a harness, for the tools whose dialog was seen to take these keys. A
/// tool that is not listed has a dialog of its own, whose choices the engine does not know, so its
/// question is shown with no answers and the person opens the terminal: the keys of one dialog
/// typed into another would choose something else (a digit that is "Yes" in one is a different
/// option of another).
pub struct Dialog {
    /// The names the harness gives these tools in its hooks.
    pub tools: &'static [&'static str],
    pub answers: &'static [Answer],
}

impl Dialog {
    /// A harness whose dialog the engine has not seen: every question it asks is shown with no
    /// answers.
    pub const UNSEEN: Dialog = Dialog {
        tools: &[],
        answers: &[],
    };
}

impl Harness {
    /// The answers the dialog of `tool` takes, none when the engine does not know that dialog.
    pub fn answers(&self, tool: &str) -> Vec<PermissionChoice> {
        self.answers_listing(self.dialog.tools, tool)
    }

    /// [`Self::answers`] with `listed` as the tools the dialog lists.
    pub fn answers_listing(&self, listed: &[&str], tool: &str) -> Vec<PermissionChoice> {
        if !listed.contains(&tool) {
            return Vec::new();
        }
        self.dialog
            .answers
            .iter()
            .map(|answer| PermissionChoice {
                keys: answer.keys.to_owned(),
                label: answer.label.to_owned(),
                kind: answer.kind.clone(),
            })
            .collect()
    }
}

/// Every harness that has a decoder.
pub const HARNESSES: &[Harness] = &[
    claude::HARNESS,
    codex::HARNESS,
    gemini::HARNESS,
    agy::HARNESS,
    cursor::HARNESS,
];

/// The harness with this registry id, when it has a decoder.
pub fn harness(id: &str) -> Option<&'static Harness> {
    HARNESSES.iter().find(|harness| harness.id == id)
}

/// A harness that keeps its conversation in a server, not in a file: there is no record to find,
/// and what it says is read through a command of its own program ([`Listing`]).
pub struct Served {
    /// The registry id of the harness, the one `Pane.terminalHarness.id` carries.
    pub id: &'static str,
    /// The name of the folder of its fixtures.
    pub slug: &'static str,
    /// The arguments of its program that print the newest `limit` messages of the session `session`.
    args: fn(session: &str, limit: usize) -> Vec<String>,
    /// A decoder that starts at the oldest message it is given.
    pub decoder: fn() -> Box<dyn Decoder>,
}

impl Served {
    /// The follower of the session `session`, run with `program`, the harness's own program as the
    /// engine found it. A session id that could not stand in a request path has none.
    pub fn listing(&self, program: PathBuf, session: &str) -> Option<Listing> {
        is_session_id(session).then(|| Listing::new(program, session, self.args, self.decoder))
    }
}

/// Every harness that is read from a server.
pub const SERVED: &[Served] = &[opencode::SERVED];

/// The served harness with this registry id, when it has a decoder.
pub fn served(id: &str) -> Option<&'static Served> {
    SERVED.iter().find(|harness| harness.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The clients type into a pane from its conversation only for the harnesses whose dialogs the
    /// engine reports, so their list is the harnesses whose dialog was seen here, whether or not
    /// answers are offered for a tool of it.
    #[test]
    fn the_clients_list_the_harnesses_whose_dialogs_are_known() {
        let known: Vec<&str> = HARNESSES
            .iter()
            .filter(|harness| !harness.dialog.answers.is_empty())
            .map(|harness| harness.id)
            .collect();
        assert_eq!(
            known,
            soyeht_protocol::client_policy::RENDERED_DIALOG_HARNESSES
        );
    }

    #[test]
    fn a_start_counts_and_a_paste_is_taken_only_in_a_release_they_were_seen_in() {
        for harness in HARNESSES {
            let prompt = &harness.prompt;
            let claims = prompt.bracketed_paste || !prompt.ready_starts.is_empty();
            assert_eq!(!prompt.seen_in.is_empty(), claims, "{}", harness.id);
        }
    }
}
