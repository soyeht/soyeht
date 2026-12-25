//! The close of a file's pane while the engine does not have what was typed in it (contract 09,
//! item 14a). The rule is `editor::close_rule`; this is where it meets the file.

use super::EditorFile;
use crate::{
    Command, Effect,
    editor::close_rule::{self, Ended, Held, Press, Yes},
    writing::rules,
};

/// The close that waits for the edits to reach the engine.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Waiting {
    #[default]
    None,
    Pane,
    /// The workspace's close, which closes the pane with it.
    Workspace,
    /// None: a workspace's close sent the edits and did not start. A write that fails is
    /// remembered for the next press, with nothing to say.
    Sent,
}

/// What a file remembers of the presses of close.
#[derive(Debug, Clone, Default)]
pub(super) struct Closes {
    waiting: Waiting,
    /// A close of this file stopped waiting because a write got no usable answer.
    failed: bool,
    /// The person answered that the edits are lost with the pane.
    losing: bool,
    /// The person typed since `Editors` last asked: a close of the workspace is off with it.
    typed: bool,
}

impl Closes {
    /// The person pressed a key that types: a close that waits for this file is not made,
    /// since they have gone on.
    pub(super) fn typed(&mut self) {
        self.waiting = Waiting::None;
        self.typed = true;
    }

    /// The text changed: what an earlier press of close found no longer says anything.
    pub(super) fn start_over(&mut self) {
        self.failed = false;
        self.losing = false;
    }

    /// The engine took an edit.
    pub(super) fn answered(&mut self) {
        self.failed = false;
    }
}

impl EditorFile {
    /// The file as a question and a line name it.
    pub(crate) fn name(&self) -> String {
        rules::file_name(Some(&self.doc.path), &self.doc.pane_id)
    }

    fn held_by(&self) -> Option<Held> {
        if self.refusal.is_some() {
            Some(Held::Refused)
        } else {
            (self.has_unsent() && self.waits_for_choice()).then_some(Held::Conflict)
        }
    }

    /// What a press of close does, apart from the conflict with the disk, which only a tab's
    /// question is about (`close_rule::conflict_question`).
    fn close_press(&self) -> Press {
        close_rule::press(
            self.is_settling(),
            !self.offline,
            self.held_by(),
            self.closes.failed,
            false,
        )
    }

    fn close_yes(&self) -> Yes {
        close_rule::yes(
            self.is_settling(),
            !self.offline,
            self.held_by(),
            self.closes.failed,
        )
    }

    /// Whether the person is asked before the pane loses its edits.
    pub(crate) fn close_asks(&self) -> bool {
        self.close_press() == Press::Ask
    }

    /// Whether a press of close, or with `losing` the answer that the edits are lost, closes the
    /// pane at once rather than after its edits are sent, or not at all.
    pub(in crate::editor) fn closes_at_once(&self, losing: bool) -> bool {
        self.close_press() == Press::Close || (losing && self.close_yes() == Yes::Drop)
    }

    fn close_effect(&self) -> Effect {
        Effect::Send(Command::ClosePane {
            pane_id: self.doc.pane_id.clone(),
        })
    }

    /// A line about this file.
    pub(in crate::editor) fn say(&self, words: &str) -> Effect {
        Effect::Say(close_rule::about(&self.name(), words))
    }

    /// Sends what waits, now: a person who asked for something does not sit out the wait before
    /// a retry.
    pub(super) fn send_now(&mut self) -> Vec<Effect> {
        if self.is_held_up() {
            self.queue.stop();
        }
        self.flush()
    }

    /// The close button. The pane closes once the engine has the edits, which saves the draft;
    /// where it cannot, the pane stays and says why, or waits for the person's answer
    /// (`close_asks`).
    pub fn close(&mut self) -> Vec<Effect> {
        self.closes.losing = false;
        match self.close_press() {
            Press::Close | Press::AskConflict => vec![self.close_effect()],
            // A yes to another question does not answer this one.
            Press::Ask => vec![self.say(self.why_it_is_asked())],
            Press::Stays(words) => vec![self.say(words)],
            Press::Send => {
                self.closes.waiting = Waiting::Pane;
                self.send_now()
            }
        }
    }

    /// The person answered that the edits are lost: the pane closes. They are dropped when the
    /// engine says the pane is closed, so a close that does not come through loses nothing. A
    /// file that has nothing to lose any more is closed as a press closes it.
    pub fn close_losing(&mut self) -> Vec<Effect> {
        match self.close_yes() {
            Yes::Drop => {
                self.closes.losing = true;
                vec![self.close_effect()]
            }
            Yes::Stays(words) => vec![self.say(words)],
            Yes::Close => self.close(),
        }
    }

    /// What the close of this file's workspace does with it, `losing` when its question named
    /// the file: the words when it holds the workspace open, else what sends its edits.
    pub(in crate::editor) fn workspace_press(
        &mut self,
        losing: bool,
    ) -> (Option<&'static str>, Vec<Effect>) {
        self.closes.losing = losing && self.close_yes() == Yes::Drop;
        if self.closes.losing {
            // What an earlier press waited for is not waited for any more.
            self.closes.waiting = Waiting::None;
            return (None, Vec::new());
        }
        match self.close_press() {
            Press::Close | Press::AskConflict => (None, Vec::new()),
            Press::Send => {
                self.closes.waiting = Waiting::Workspace;
                (None, self.send_now())
            }
            Press::Stays(words) => (Some(words), Vec::new()),
            // The question did not name it.
            Press::Ask => (Some(self.why_it_is_asked()), Vec::new()),
        }
    }

    fn why_it_is_asked(&self) -> &'static str {
        close_rule::why_it_stays(match self.held_by() {
            _ if self.offline => Ended::Lost,
            Some(Held::Refused) => Ended::Refused,
            Some(Held::Conflict) => Ended::Conflict,
            None => Ended::Failed,
        })
    }

    /// Whether the person typed since the last time this was asked.
    pub(in crate::editor) fn take_typed(&mut self) -> bool {
        std::mem::take(&mut self.closes.typed)
    }

    /// The workspace's close is off, and with it the answer that these edits are lost.
    pub(in crate::editor) fn keep(&mut self) {
        self.closes.losing = false;
    }

    /// The workspace's close did not start, another file holding it: this one is not waited
    /// for, and what the person answered about it is not kept.
    pub(in crate::editor) fn not_started(&mut self) {
        self.keep();
        if self.closes.waiting == Waiting::Workspace {
            self.closes.waiting = Waiting::Sent;
        }
    }

    /// The person called the workspace's close off by typing: this file is not waited for by it
    /// any more, and says nothing about it later.
    pub(in crate::editor) fn leave_workspace_close(&mut self) {
        if self.closes.waiting == Waiting::Workspace {
            self.closes.waiting = Waiting::None;
        }
    }

    /// Whether the close of its workspace waits for this file.
    pub(in crate::editor) fn holds_a_workspace_close(&self) -> bool {
        self.is_settling() && !self.closes.losing
    }

    /// A close that waited for these edits stops, for `ended`: the words why, when one did.
    /// `workspace` is whether the close of its workspace waits.
    pub(in crate::editor) fn stop_waiting(
        &mut self,
        ended: Ended,
        workspace: bool,
    ) -> Option<&'static str> {
        let waiting = std::mem::take(&mut self.closes.waiting);
        let waited = matches!(waiting, Waiting::Pane | Waiting::Workspace)
            || (workspace && self.holds_a_workspace_close());
        if waited || waiting == Waiting::Sent {
            self.closes.failed |= ended == Ended::Failed;
        }
        waited.then(|| close_rule::why_it_stays(ended))
    }

    /// The engine has the edits: the close of the pane that waited for them is made.
    pub(super) fn finish_close(&mut self) -> Option<Effect> {
        (std::mem::take(&mut self.closes.waiting) == Waiting::Pane).then(|| self.close_effect())
    }

    /// The path to name when the pane goes with text the person did not answer for.
    pub(in crate::editor) fn lost_path(&self) -> Option<&str> {
        (self.is_settling() && !self.closes.losing).then_some(self.doc.path.as_str())
    }
}
