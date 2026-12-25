//! Quitting while typed text is not in its file (contract 09, item 14a): what the files are
//! called, what the question says and when it is asked. The cases are
//! `contracts/vectors/quit-unsent-edits.json`, which today the Windows and Linux app passes here.

use soyeht_protocol::client_policy::{
    CAPS_QUIT_FILES_NAMED, QUIT_UNSENT_LOSS, UNSENT_EDITS_MORE, UNSENT_EDITS_NAMED,
};

/// A file whose last changes only this app has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnsentFile {
    /// Its path in its folder, which tells it from another.
    pub path: String,
    /// The engine's words, when it refused the changes.
    pub refusal: Option<String>,
    /// Whether a send may still bring them to the engine.
    pub may_arrive: bool,
}

/// What each file of `files` is called among them, sorted: its name, behind its folder when
/// another of them has that name.
fn names(files: &[UnsentFile]) -> Vec<String> {
    let parts: Vec<(Option<&str>, &str)> = files
        .iter()
        .map(|file| {
            let mut from_the_end = file
                .path
                .rsplit(['/', '\\'])
                .filter(|part| !part.is_empty());
            let name = from_the_end.next().unwrap_or(&file.path);
            (from_the_end.next(), name)
        })
        .collect();
    let mut names: Vec<String> = parts
        .iter()
        .map(|(folder, name)| {
            let shared = parts.iter().filter(|(_, other)| other == name).count() > 1;
            match folder {
                Some(folder) if shared => format!("{folder}/{name}"),
                _ => (*name).to_owned(),
            }
        })
        .collect();
    names.sort_unstable();
    names
}

/// What is said of `files`: the first few by name and how many more; `None` when there are none.
pub fn sentence(files: &[UnsentFile]) -> Option<String> {
    let names = names(files);
    if names.is_empty() {
        return None;
    }
    let mut said = names[..names.len().min(CAPS_QUIT_FILES_NAMED)].join(", ");
    let others = names.len().saturating_sub(CAPS_QUIT_FILES_NAMED);
    if others > 0 {
        said = UNSENT_EDITS_MORE
            .replace("{files}", &said)
            .replace("{count}", &others.to_string());
    }
    Some(UNSENT_EDITS_NAMED.replace("{files}", &said))
}

/// The whole message of the question a quit asks about `files`: what is not in them, each thing
/// the engine said in refusing once, and what quitting does.
fn question(files: &[UnsentFile]) -> Option<String> {
    let mut refusals: Vec<&str> = files
        .iter()
        .filter_map(|file| file.refusal.as_deref())
        .collect();
    refusals.sort_unstable();
    refusals.dedup();
    let mut said = vec![sentence(files)?];
    said.extend(refusals.into_iter().map(str::to_owned));
    said.push(QUIT_UNSENT_LOSS.to_owned());
    Some(said.join(" "))
}

/// Where a request to quit stands. A request that comes while one is decided asks nothing of its
/// own: the decision answers it.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub enum Quit {
    /// The app stays open.
    #[default]
    Open,
    /// What waits is being sent.
    Sending,
    /// The question is on screen, with this message.
    Asking(String),
    /// The app is quitting.
    Leaving,
}

impl Quit {
    /// The person asks to quit, `holds` while a file holds changes only the app has. True when
    /// the caller is to send them, and to call `sent` once they arrived or the time is over.
    pub fn requested(&mut self, holds: bool) -> bool {
        if *self != Self::Open {
            return false;
        }
        *self = if holds { Self::Sending } else { Self::Leaving };
        holds
    }

    /// The send is over, with `files` still not in the engine.
    pub fn sent(&mut self, files: &[UnsentFile]) {
        if *self == Self::Sending {
            *self = question(files).map_or(Self::Leaving, Self::Asking);
        }
    }

    /// The person's answer: `quit` loses what the app holds, and nothing else does.
    pub fn answered(&mut self, quit: bool) {
        if matches!(self, Self::Asking(_)) {
            *self = if quit { Self::Leaving } else { Self::Open };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{cases, text};
    use serde_json::Value;

    fn list(value: &Value) -> impl Iterator<Item = &Value> {
        value.as_array().unwrap().iter()
    }

    fn file(value: &Value) -> UnsentFile {
        let path = value.get("path").unwrap_or(&value["file"]);
        UnsentFile {
            path: text(path).to_owned(),
            refusal: None,
            may_arrive: false,
        }
    }

    #[test]
    fn the_files_are_said_as_the_vector_says() {
        for case in cases("quit-unsent-edits", "sentences") {
            let files: Vec<UnsentFile> = list(&case["files"]).map(file).collect();
            let said = sentence(&files);
            assert_eq!(
                said.as_deref(),
                case["sentence"].as_str(),
                "{}",
                case["name"]
            );
        }
    }

    #[test]
    fn a_request_to_quit_goes_as_the_vector_says() {
        for case in cases("quit-unsent-edits", "quits") {
            let name = &case["name"];
            let mut quit = Quit::Open;
            for request in list(&case["requests"]) {
                let held = &request["held"];
                let holds = list(held).next().is_some();
                assert_eq!(quit.requested(holds), holds, "{name}");
                if request.get("requestedAgain").is_some() {
                    assert!(!quit.requested(holds), "{name}");
                }
                let left: Vec<UnsentFile> = list(held)
                    .filter(|held| text(&held["send"]) != "sent")
                    .map(|held| UnsentFile {
                        refusal: held["words"].as_str().map(str::to_owned),
                        ..file(held)
                    })
                    .collect();
                quit.sent(&left);
                let asked = match &quit {
                    Quit::Asking(message) => Some(message.as_str()),
                    _ => None,
                };
                assert_eq!(asked, request["asked"].as_str(), "{name}");
                if asked.is_some() {
                    quit.answered(text(&request["answer"]) == "quit");
                }
                let quits = request["quits"].as_bool().unwrap();
                assert_eq!(quit == Quit::Leaving, quits, "{name}");
                let mut still: Vec<&str> = left.iter().map(|file| file.path.as_str()).collect();
                still.sort_unstable();
                let wanted: Vec<&str> = list(&request["stillHeld"]).map(text).collect();
                assert_eq!(still, wanted, "{name}");
            }
        }
    }
}
