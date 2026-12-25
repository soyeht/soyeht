//! What the close of a file's pane does while the engine does not have what was typed in it
//! (contract 09, item 14a): the pane stays and says why, or the person is asked, so that they
//! always have a way out that they choose and nothing is dropped without it. The cases are
//! `contracts/vectors/editor-close.json`.

use crate::pane_close::FOLDER_PLACE;
use soyeht_protocol::client_policy::{
    EDITOR_EDITS_CLOSE_AGAIN, EDITOR_EDITS_CLOSE_CONFLICT, EDITOR_EDITS_CLOSE_HELD,
    EDITOR_EDITS_CLOSE_OFFLINE, EDITOR_EDITS_LOST_ON_CLOSE,
};

/// What holds the edits until the person decides about them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Held {
    /// The engine refused them.
    Refused,
    /// A conflict the person has not seen.
    Conflict,
}

/// What a press of close does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    /// Nothing is missing: the pane closes.
    Close,
    /// The person is asked whether to lose the edits, naming the file.
    Ask,
    /// The person is told of the conflict with the disk before the tab closes; the draft stays.
    AskConflict,
    /// The edits are sent, and the pane closes once the engine has them.
    Send,
    /// The pane stays and says why.
    Stays(&'static str),
}

/// What ended the wait of a close for its edits, short of the engine taking them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    Refused,
    Conflict,
    /// The connection ended.
    Lost,
    /// A write got no answer the client could use, with the connection up.
    Failed,
}

/// What a press of close does with a file: `unsent` while the engine lacks something typed in it,
/// `failed` after a close of it that a failed write stopped, `conflict` for an editor tab whose
/// file is in conflict with the disk.
pub fn press(
    unsent: bool,
    connected: bool,
    held: Option<Held>,
    failed: bool,
    conflict: bool,
) -> Press {
    if unsent && (held.is_some() || (connected && failed)) {
        Press::Ask
    } else if conflict {
        Press::AskConflict
    } else if !unsent {
        Press::Close
    } else if !connected {
        Press::Stays(EDITOR_EDITS_CLOSE_OFFLINE)
    } else {
        Press::Send
    }
}

/// What the yes to a question does with the file as it is by then.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Yes {
    /// The pane closes and the edits are dropped.
    Drop,
    /// Nothing is closed or dropped, and this is said.
    Stays(&'static str),
    /// The file has nothing to lose any more: it is closed as a press closes it, after its
    /// edits are sent.
    Close,
}

/// The arguments are those of `press`; a conflict has no say once it is answered.
pub fn yes(unsent: bool, connected: bool, held: Option<Held>, failed: bool) -> Yes {
    match press(unsent, connected, held, failed, false) {
        Press::Ask if connected => Yes::Drop,
        Press::Ask => Yes::Stays(EDITOR_EDITS_CLOSE_OFFLINE),
        Press::Stays(words) => Yes::Stays(words),
        _ => Yes::Close,
    }
}

/// Why a pane that waited to close stays.
pub fn why_it_stays(ended: Ended) -> &'static str {
    match ended {
        Ended::Refused => EDITOR_EDITS_CLOSE_HELD,
        Ended::Conflict => EDITOR_EDITS_CLOSE_CONFLICT,
        Ended::Lost => EDITOR_EDITS_CLOSE_OFFLINE,
        Ended::Failed => EDITOR_EDITS_CLOSE_AGAIN,
    }
}

/// The words about the file named `name`, as the window says them.
pub fn about(name: &str, words: &str) -> String {
    format!("{name}: {words}")
}

/// The title and the message of the question before the pane of `name` loses its edits; the word
/// that answers yes is "Close", as for any pane.
pub fn question(name: &str) -> (String, &'static str) {
    (format!("Close {name}?"), EDITOR_EDITS_LOST_ON_CLOSE)
}

/// The title and the message of the question before a tab in conflict with the disk closes.
pub fn conflict_question(name: &str) -> (String, String) {
    (
        format!("Close {name}?"),
        format!("Its changes conflict with the file on disk. The draft stays on {FOLDER_PLACE}."),
    )
}

/// The message of a workspace's question when the files named `names` lose their edits with it.
pub fn workspace_message(mut names: Vec<String>, message: &str) -> String {
    if names.is_empty() {
        return message.to_owned();
    }
    names.sort();
    let names = names.join(", ");
    format!("{names}: {EDITOR_EDITS_LOST_ON_CLOSE} {message}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{cases, strings, text};
    use serde_json::Value;

    /// The words of the client policy that a case names.
    fn words(key: &Value) -> &'static str {
        match key.as_str().unwrap() {
            "editorEditsCloseOffline" => EDITOR_EDITS_CLOSE_OFFLINE,
            "editorEditsCloseHeld" => EDITOR_EDITS_CLOSE_HELD,
            "editorEditsCloseConflict" => EDITOR_EDITS_CLOSE_CONFLICT,
            "editorEditsCloseAgain" => EDITOR_EDITS_CLOSE_AGAIN,
            other => panic!("{other}"),
        }
    }

    fn held(case: &Value) -> Option<Held> {
        match case["held"].as_str() {
            Some("refused") => Some(Held::Refused),
            Some("conflict") => Some(Held::Conflict),
            None => None,
            Some(other) => panic!("{other}"),
        }
    }

    fn flag(case: &Value, key: &str) -> bool {
        case[key].as_bool().unwrap()
    }

    fn pressed(case: &Value, conflict: bool) -> Press {
        press(
            flag(case, "unsent"),
            flag(case, "connected"),
            held(case),
            flag(case, "writeFailedAClose"),
            conflict,
        )
    }

    fn wanted(case: &Value) -> Press {
        match text(&case["then"]) {
            "close" => Press::Close,
            "ask" => Press::Ask,
            "askConflict" => Press::AskConflict,
            "send" => Press::Send,
            "stays" => Press::Stays(words(&case["words"])),
            other => panic!("{other}"),
        }
    }

    #[test]
    fn a_press_of_close_does_what_the_vector_says() {
        for case in cases("editor-close", "press") {
            let done = pressed(&case, flag(&case, "tabInConflict"));
            assert_eq!(done, wanted(&case), "{}", case["name"]);
        }
    }

    #[test]
    fn a_yes_does_what_the_vector_says() {
        for case in cases("editor-close", "yes") {
            let answered = yes(
                flag(&case, "unsent"),
                flag(&case, "connected"),
                held(&case),
                flag(&case, "writeFailedAClose"),
            );
            match text(&case["then"]) {
                "drop" => assert_eq!(answered, Yes::Drop, "{}", case["name"]),
                "stays" => {
                    let said = Yes::Stays(words(&case["words"]));
                    assert_eq!(answered, said, "{}", case["name"]);
                }
                _ => {
                    assert_eq!(answered, Yes::Close, "{}", case["name"]);
                    assert_eq!(pressed(&case, false), wanted(&case), "{}", case["name"]);
                }
            }
        }
    }

    #[test]
    fn a_close_that_stops_waiting_says_what_the_vector_says() {
        for case in cases("editor-close", "stopped") {
            let ended = match text(&case["write"]) {
                "refused" => Ended::Refused,
                "conflict" => Ended::Conflict,
                "lost" => Ended::Lost,
                "failed" => Ended::Failed,
                other => panic!("{other}"),
            };
            assert_eq!(
                why_it_stays(ended),
                words(&case["words"]),
                "{}",
                case["name"]
            );
        }
    }

    #[test]
    fn the_questions_name_the_files_as_the_vector_says() {
        let places = crate::testing::vector("pane-close")["places"].clone();
        let here = |value: &Value| text(value).replace("{place}", text(&places["desktop"]));
        for case in cases("editor-close", "questions") {
            let names = strings(&case["files"]);
            if let Some(message) = case.get("workspaceMessage") {
                let made = workspace_message(names, &here(message));
                assert_eq!(made, here(&case["message"]), "{}", case["name"]);
                continue;
            }
            let (title, message) = if case["tabInConflict"] == true {
                conflict_question(&names[0])
            } else {
                let (title, message) = question(&names[0]);
                (title, message.to_owned())
            };
            assert_eq!(title, text(&case["title"]), "{}", case["name"]);
            assert_eq!(message, here(&case["message"]), "{}", case["name"]);
        }
    }
}
