//! The failure line the window shows under its top bar, and its log line.
//!
//! Every failure the person is told about goes through [`State::report`], so each one is also
//! written to the log (`soyeht_platform::log`) with a bounded `kind` and never its message,
//! which can carry a path or an engine's own words.

use super::State;
use crate::Connection;
use soyeht_platform::log;
use soyeht_protocol::client_policy::EDITOR_EDITS_LOST_WITH_PANE;

/// The kinds a reported failure logs as: what could not be done, in one place so that a kind is
/// never typed twice.
pub mod kind {
    pub const AGENT_NOT_STARTED: &str = "agent_not_started";
    pub const ATTACH_PICKER_CLOSED: &str = "attach_picker_closed";
    pub const ATTACH_PICKER_FAILED: &str = "attach_picker_failed";
    pub const ATTENTION_UNREADABLE: &str = "attention_unreadable";
    pub const COMPANION_UNAVAILABLE: &str = "companion_unavailable";
    pub const DISCONNECTED: &str = "disconnected";
    pub const EDITOR_NOT_DONE: &str = "editor_not_done";
    pub const EDITOR_PASTE_REFUSED: &str = "editor_paste_refused";
    pub const EVENT_UNREADABLE: &str = "event_unreadable";
    pub const FOLDER_NAME_NOT_TEXT: &str = "folder_name_not_text";
    pub const FOLDER_PATH_INVALID: &str = "folder_path_invalid";
    pub const FOLDER_PICKER_FAILED: &str = "folder_picker_failed";
    pub const FOLDER_NOT_CHOOSABLE: &str = "folder_not_choosable";
    pub const LAYOUT_NOT_EQUALIZED: &str = "layout_not_equalized";
    pub const LAYOUT_NOT_MOVED: &str = "layout_not_moved";
    pub const LAYOUT_NOT_RESIZED: &str = "layout_not_resized";
    pub const LAYOUT_NOT_SAVED: &str = "layout_not_saved";
    pub const LAYOUT_UNREADABLE: &str = "layout_unreadable";
    pub const LINK_NOT_OPENED: &str = "link_not_opened";
    pub const LOOP_UNREADABLE: &str = "loop_unreadable";
    pub const NEW_AGENT_REFUSED: &str = "new_agent_refused";
    pub const PERMISSION_UNREADABLE: &str = "permission_unreadable";
    pub const PREFERENCE_NOT_SAVED: &str = "preference_not_saved";
    pub const PROJECT_TRUST_NOT_SAVED: &str = "project_trust_not_saved";
    pub const PROJECT_TRUST_REFUSED: &str = "project_trust_refused";
    pub const PROMPT_NOT_SENT: &str = "prompt_not_sent";
    pub const QUESTION_UNREADABLE: &str = "question_unreadable";
    pub const REQUEST_FAILED: &str = "request_failed";
    pub const SUPERVISOR_LOST: &str = "supervisor_lost";
    pub const TASKS_UNREADABLE: &str = "tasks_unreadable";
    pub const TRANSCRIPT_UNREADABLE: &str = "transcript_unreadable";
    pub const WRITING_EDIT_REFUSED: &str = "writing_edit_refused";
}

/// The log line of a failure that was told to the person.
const EVENT: &str = "desktop.problem";

impl State {
    /// Tells the person `text` in the window's failure line, and logs `kind` (one of [`kind`]).
    /// `text` is for the person and stays out of the log.
    pub fn report(&mut self, kind: &str, text: impl Into<String>) {
        log::event(EVENT, &[("kind", kind)]);
        self.editor_line = kind == kind::EDITOR_NOT_DONE;
        self.problem = Some(text.into());
    }

    /// Says which files went with text the engine did not have. Panes that close one after the
    /// other, as those of a workspace another client closes, are named in one line.
    pub fn report_lost(&mut self, paths: Vec<String>) {
        let line = |paths: &[String]| format!("{EDITOR_EDITS_LOST_WITH_PANE} {}", paths.join(", "));
        if self.problem != Some(line(&self.lost)) {
            self.lost.clear();
        }
        self.lost.extend(paths);
        self.lost.sort_unstable();
        self.lost.dedup();
        let said = line(&self.lost);
        self.report(kind::EDITOR_NOT_DONE, said);
    }

    /// The engine cannot be reached: said, instead of dropping what the person did.
    pub fn report_disconnected(&mut self) {
        self.report(kind::DISCONNECTED, crate::Error::Disconnected.to_string());
    }

    /// A folder the platform picked has a name that is not text.
    pub fn report_folder_name_not_text(&mut self) {
        self.report(
            kind::FOLDER_NAME_NOT_TEXT,
            "That folder's name is not text Soyeht can use.",
        );
    }

    /// A message came back for a pane that has already closed.
    pub(crate) fn report_prompt_not_sent(&mut self) {
        self.report(
            kind::PROMPT_NOT_SENT,
            "Your message was not sent because its pane closed.",
        );
    }

    /// Like [`State::report`], for a failure that carries a cause: `cause` is its
    /// [`log::Failure::failure_kind`], logged after `kind`.
    pub fn report_failure(&mut self, kind: &str, cause: &str, text: impl Into<String>) {
        self.report(&format!("{kind}.{cause}"), text);
    }

    /// A request the engine refused or could not answer: told, and nothing more to do.
    pub(super) fn request_failed(&mut self, cause: &str, message: String) -> Vec<super::Effect> {
        self.clear_all_closing();
        // A request the lost connection took with it says nothing over what the editor said of
        // the text that waits for the next one.
        if self.connection != Connection::Connected && self.editor_line && self.problem.is_some() {
            log::event(EVENT, &[("kind", kind::REQUEST_FAILED)]);
            return Vec::new();
        }
        self.report_failure(kind::REQUEST_FAILED, cause, message);
        Vec::new()
    }

    /// The failure the window shows, if any.
    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    /// The person dismissed the failure line.
    pub fn dismiss_problem(&mut self) {
        self.problem = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Error;
    use crate::event::Event;
    use soyeht_platform::log::Failure;
    use soyeht_protocol::profile::DESKTOP_LOG;
    use std::fs;

    #[test]
    fn a_folder_whose_name_is_not_text_is_told_to_the_person() {
        let mut state = State::default();
        state.report_folder_name_not_text();
        assert_eq!(
            state.problem(),
            Some("That folder's name is not text Soyeht can use.")
        );
    }

    #[test]
    fn a_reported_failure_is_shown_and_logged_by_its_kind_alone() {
        let root = std::env::temp_dir().join(format!("soyeht-problem-log-{}", std::process::id()));
        let path = root.join("logs").join(DESKTOP_LOG);
        log::to_file(&path).unwrap();

        let mut state = State::default();
        state.report(
            kind::LAYOUT_NOT_SAVED,
            "Couldn't save /home/someone/secret.",
        );
        assert_eq!(state.problem(), Some("Couldn't save /home/someone/secret."));
        state.apply(Event::Problem {
            cause: "not_found".to_owned(),
            message: "No such file /home/someone/other".to_owned(),
        });

        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains(r#"{"event":"desktop.problem","kind":"layout_not_saved"}"#));
        assert!(text.contains(r#"{"event":"desktop.problem","kind":"request_failed.not_found"}"#));
        assert!(
            !text.contains("someone"),
            "the text of a banner is not logged"
        );
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn files_lost_one_after_the_other_are_named_in_one_line() {
        let mut state = State::default();
        state.report_lost(vec!["src/b.rs".into()]);
        state.report_lost(vec!["src/a.rs".into()]);
        let line = format!("{EDITOR_EDITS_LOST_WITH_PANE} src/a.rs, src/b.rs");
        assert_eq!(state.problem(), Some(line.as_str()));
        // Dismissed, what comes next is a line of its own.
        state.dismiss_problem();
        state.report_lost(vec!["src/c.rs".into()]);
        let line = format!("{EDITOR_EDITS_LOST_WITH_PANE} src/c.rs");
        assert_eq!(state.problem(), Some(line.as_str()));
    }

    #[test]
    fn a_request_the_lost_connection_took_does_not_cover_the_editors_line() {
        let mut state = State::default();
        let lost = || Event::Problem {
            cause: Error::Disconnected.failure_kind(),
            message: Error::Disconnected.to_string(),
        };
        // Any other line is covered, and so is the editor's while the connection is up.
        state.report(kind::LINK_NOT_OPENED, "Not opened.");
        state.apply(lost());
        assert_eq!(
            state.problem(),
            Some(Error::Disconnected.to_string().as_str())
        );
        state.report(kind::EDITOR_NOT_DONE, "a.rs: waits.");
        state.apply(lost());
        assert_eq!(state.problem(), Some("a.rs: waits."));
        state.connection = Connection::Connected;
        state.apply(lost());
        assert_eq!(
            state.problem(),
            Some(Error::Disconnected.to_string().as_str())
        );
    }

    #[test]
    fn dismissing_clears_the_failure_line() {
        let mut state = State::default();
        state.report(kind::DISCONNECTED, "Connection interrupted.");
        assert_eq!(state.problem(), Some("Connection interrupted."));
        state.dismiss_problem();
        assert_eq!(state.problem(), None);
    }

    #[test]
    fn a_failure_of_the_client_logs_its_class_not_its_message() {
        assert_eq!(Error::Busy.failure_kind(), "busy");
        assert_eq!(Error::Disconnected.failure_kind(), "disconnected");
        let late = Error::Timeout("pane.list".into());
        assert_eq!(late.failure_kind(), "timeout");
        assert!(
            !late.to_string().contains("pane.list"),
            "a person does not know it"
        );
        let missing = Error::Io(std::io::Error::from(std::io::ErrorKind::NotFound));
        assert_eq!(missing.failure_kind(), "io:NotFound");
    }

    #[test]
    fn a_failed_start_keeps_the_engines_reason_and_says_the_message_is_back() {
        let mut state = State {
            failed_start: Some(crate::new_agent::NewAgent::default()),
            ..State::default()
        };
        state.apply(Event::Problem {
            cause: "not_found".to_owned(),
            message: "Folder does not exist".to_owned(),
        });
        assert!(state.take_failed_start().is_some());
        assert_eq!(
            state.problem(),
            Some("Folder does not exist. Your message is back in the form.")
        );

        state.dismiss_problem();
        state.failed_start = Some(crate::new_agent::NewAgent::default());
        assert!(state.take_failed_start().is_some());
        assert_eq!(
            state.problem(),
            Some("The agent could not start. Your message is back in the form.")
        );
    }

    #[test]
    fn starting_an_agent_clears_prior_problems_and_never_repeats_the_return_note() {
        use super::super::workspaces::FolderOpening;

        let mut state = State::default();
        let form = crate::new_agent::NewAgent::default();
        state.report(kind::LINK_NOT_OPENED, "Couldn't open link.");
        let opening = FolderOpening::New {
            name: "work".to_owned(),
            path: "/work".to_owned(),
        };
        state.begin_start(1, &form, opening);
        assert_eq!(state.problem(), None);
        state.apply(Event::OpenFailed { ticket: 1 });
        assert!(state.take_failed_start().is_some());
        let expected = "The agent could not start. Your message is back in the form.";
        assert_eq!(state.problem(), Some(expected));

        state.failed_start = Some(form);
        assert!(state.take_failed_start().is_some());
        assert_eq!(state.problem(), Some(expected));
    }
}
