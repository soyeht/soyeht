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
    shown::{ShownDialog, ShownPrompt},
    shown_box::ShownBox,
};
use soyeht_protocol::PermissionOptionKind;
use std::{
    collections::BTreeMap,
    ffi::OsString,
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

/// What was seen, in the program itself, of a harness's input prompt (ADR 0194). A fact that was
/// not seen is false: the message is then typed in the terminal.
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
    /// How the screen draws the prompt. A message is typed only while the screen shows this, so
    /// one that is not described here is never typed into.
    pub shown: Option<&'static ShownPrompt>,
}

impl Prompt {
    /// A harness whose prompt the engine has not seen.
    pub const UNSEEN: Prompt = Prompt {
        bracketed_paste: false,
        ready_starts: &[],
        seen_in: "",
        shown: None,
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
    /// Whether every release of the harness that the view shows tells this dialog to the engine.
    /// A client types into a pane from its conversation only then: it does not know the release,
    /// and a message typed while a dialog nobody told is up takes the choice the dialog
    /// highlights. Gemini CLI is given no hook from 0.60.0, and the runs of ADR 0194 ("Gemini CLI
    /// from 0.60.0") showed its view `live` on 0.60.0 and 0.74.1 with no question to be told.
    pub told_by_every_release: bool,
    /// The names the harness gives these tools in its hooks.
    pub tools: &'static [&'static str],
    pub answers: &'static [Answer],
    /// How the screen draws the dialog. A hook can tell a question before its dialog is shown, or
    /// after it is gone, so an answer is offered, and typed, only while the screen shows this for
    /// the line told: a dialog that is not described here has no answers.
    pub shown: Option<&'static ShownDialog>,
    /// Set for a harness whose hook tells every question of one reply at once, in no order: what
    /// it told last says nothing of the others, so once two were told, or one could not be read,
    /// the engine holds all answers back until the turn ends or the last one told ran.
    pub at_once: bool,
}

impl Dialog {
    /// A harness whose dialog the engine has not seen: every question it asks is shown with no
    /// answers.
    pub const UNSEEN: Dialog = Dialog {
        told_by_every_release: false,
        tools: &[],
        answers: &[],
        shown: None,
        at_once: false,
    };
}

impl Dialog {
    /// Whether the engine is told of the harness's questions whatever release runs: its dialog was
    /// seen, and every release the view shows tells it. Whether its questions get answers on the
    /// phone says nothing here.
    pub fn reports_every_question(&self) -> bool {
        self.told_by_every_release && !self.answers.is_empty()
    }
}

impl Harness {
    /// The answers the dialog of `tool` takes, none when the engine does not know that dialog or
    /// cannot tell it on the screen.
    pub fn answers(&self, tool: &str) -> Vec<PermissionChoice> {
        if self.dialog.shown.is_none() || !self.dialog.tools.contains(&tool) {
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
    /// What was seen of its input prompt.
    pub prompt: Prompt,
}

impl Served {
    /// The follower of the session `session`, run with `program`, the harness's own program as the
    /// engine found it, only `environment`, and in `folder`, where the harness runs. A session id
    /// that could not stand in a request path has none.
    pub fn listing(
        &self,
        program: PathBuf,
        environment: BTreeMap<OsString, OsString>,
        folder: PathBuf,
        session: &str,
    ) -> Option<Listing> {
        is_session_id(session).then(|| {
            Listing::new(
                program,
                environment,
                folder,
                session,
                self.args,
                self.decoder,
            )
        })
    }
}

/// Every harness that is read from a server.
pub const SERVED: &[Served] = &[opencode::SERVED];

/// The served harness with this registry id, when it has a decoder.
pub fn served(id: &str) -> Option<&'static Served> {
    SERVED.iter().find(|harness| harness.id == id)
}

/// What was seen of the input prompt of the harness with this registry id, however its
/// conversation is read.
pub fn prompt(id: &str) -> Option<&'static Prompt> {
    harness(id)
        .map(|harness| &harness.prompt)
        .or_else(|| served(id).map(|harness| &harness.prompt))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The clients type into a pane from its conversation only for the harnesses whose dialogs the
    /// engine reports, so their list is the harnesses whose dialog was seen here, whether or not
    /// answers are offered for a tool of it, and is told by every release the view shows.
    #[test]
    fn the_clients_list_the_harnesses_whose_dialogs_are_known() {
        let known: Vec<&str> = HARNESSES
            .iter()
            .filter(|harness| harness.dialog.reports_every_question())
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

    /// A message a client types ends in Enter, which a dialog takes as the choice it shows: a
    /// harness that can show a dialog the engine was not told about is never typed into.
    #[test]
    fn a_harness_that_does_not_tell_every_dialog_is_not_in_the_clients_list() {
        for harness in HARNESSES
            .iter()
            .filter(|harness| !harness.dialog.told_by_every_release)
        {
            assert!(
                !soyeht_protocol::client_policy::RENDERED_DIALOG_HARNESSES.contains(&harness.id),
                "{}",
                harness.id
            );
        }
    }
}
