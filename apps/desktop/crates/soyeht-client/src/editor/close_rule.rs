//! What the close of a file's pane does while the engine does not have what was typed in it
//! (contract 09, item 14a): the pane stays and says why, or the person is asked, so that they
//! always have a way out that they choose and nothing is dropped without it. The cases are
//! `contracts/vectors/editor-close.json`.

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
/// `failed` after a close of it that a failed write stopped.
pub fn press(unsent: bool, connected: bool, held: Option<Held>, failed: bool) -> Press {
    if !unsent {
        Press::Close
    } else if held.is_some() {
        Press::Ask
    } else if !connected {
        Press::Stays(EDITOR_EDITS_CLOSE_OFFLINE)
    } else if failed {
        Press::Ask
    } else {
        Press::Send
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

    #[test]
    fn a_press_of_close_does_what_the_vector_says() {
        for case in cases("editor-close", "press") {
            let flag = |key: &str| case[key].as_bool().unwrap();
            let wanted = match text(&case["then"]) {
                "close" => Press::Close,
                "ask" => Press::Ask,
                "send" => Press::Send,
                "stays" => Press::Stays(words(&case["words"])),
                other => panic!("{other}"),
            };
            let done = press(
                flag("unsent"),
                flag("connected"),
                held(&case),
                flag("writeFailedAClose"),
            );
            assert_eq!(done, wanted, "{}", case["name"]);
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
        for case in cases("editor-close", "questions") {
            let names = strings(&case["files"]);
            match case["workspaceMessage"].as_str() {
                Some(message) => assert_eq!(
                    workspace_message(names, message),
                    text(&case["message"]),
                    "{}",
                    case["name"]
                ),
                None => {
                    let (title, message) = question(&names[0]);
                    assert_eq!(title, text(&case["title"]), "{}", case["name"]);
                    assert_eq!(message, text(&case["message"]), "{}", case["name"]);
                }
            }
        }
    }
}
