//! What a tool call says of itself in a line: the ticker of the pane's header (a finished edit
//! reads "Edited calc.py" after a check mark) and the row of the transcript (the kind, the file
//! and the lines the diff added and removed). A file is named by its file name, never by the path
//! an agent happened to pass, and the words follow the call's kind
//! (`contracts/vectors/agent-transcript.json`: `ticker` and `toolLines`).

use crate::needs_you::clipped;
use crate::permission_preview::{self, Kind};
use crate::tool_row::row_text;
use soyeht_protocol::client_policy::CAPS_TICKER_SUBJECT_CHARS;
use soyeht_protocol::{PermissionFileChange, ToolCall, ToolStatus};
use std::path::Path;

/// How a kind of tool call is told in the ticker: under way ("Editing") and done ("Edited").
fn words(kind: &str) -> Option<(&'static str, &'static str)> {
    Some(match kind {
        "read" => ("Reading", "Read"),
        "edit" => ("Editing", "Edited"),
        "delete" => ("Deleting", "Deleted"),
        "move" => ("Moving", "Moved"),
        "search" => ("Searching", "Searched"),
        "execute" => ("Running", "Ran"),
        "fetch" => ("Fetching", "Fetched"),
        _ => return None,
    })
}

/// The last part of a path, whichever separator it uses. A path that is only separators ("/") is
/// its own name.
fn file_name(path: &str) -> &str {
    let trimmed = path.trim_end_matches(['/', '\\']);
    if trimmed.is_empty() {
        return path;
    }
    trimmed.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// Whether a title is a path an agent passed as it is: no space, and a separator in it.
fn is_path(title: &str) -> bool {
    !title.is_empty() && !title.contains(char::is_whitespace) && title.contains(['/', '\\'])
}

/// Whether a call of this kind works on the files it names, so it is told by its file. Any
/// other, a command above all, is told by its title: its location is only where it ran.
fn names_its_file(kind: Option<&str>) -> bool {
    matches!(kind, Some("read" | "edit" | "delete" | "move"))
}

/// What the call works on: the file name of its first location when its kind works on files (or it
/// has no title), else the title, with the folder of the workspace (`root`) taken off its paths as
/// its row does (`tool_row`: "cat /work/a.py" reads "cat a.py"), and cut to its file name when it
/// is a path.
pub fn subject(tool: &ToolCall, root: Option<&Path>) -> String {
    let title = tool.title.trim();
    if let Some(location) = tool.locations.first()
        && (names_its_file(tool.kind.as_deref()) || title.is_empty())
    {
        return file_name(&location.path).to_owned();
    }
    if is_path(title) {
        file_name(title).to_owned()
    } else {
        row_text(tool, root).title.trim().to_owned()
    }
}

/// The subject as the header says it: its first line, runs of whitespace as one space, cut at
/// `tickerSubjectChars` of `x-clientPolicy`. A row of the transcript tells it whole.
fn headline(subject: &str) -> String {
    let line = subject
        .trim()
        .split(['\n', '\r'])
        .next()
        .unwrap_or_default();
    let words: Vec<&str> = line.split_whitespace().collect();
    clipped(&words.join(" "), CAPS_TICKER_SUBJECT_CHARS)
}

/// The parts that say something, with one space between them.
fn said(parts: &[&str]) -> String {
    let parts: Vec<&str> = parts
        .iter()
        .copied()
        .filter(|part| !part.is_empty())
        .collect();
    parts.join(" ")
}

/// The ticker's entry for a call. A call of a kind with words is told with them: a check mark and
/// "Edited calc.py" when it is done, "Editing calc.py" while it runs, a cross and "Editing
/// calc.py failed", "Waiting: Editing calc.py", "Cancelled: Editing calc.py"; any other is told
/// with its status and the subject ("Done: cargo test"), or its kind when nothing names it.
pub fn describe(tool: &ToolCall, root: Option<&Path>) -> String {
    let subject = headline(&subject(tool, root));
    let kind = tool.kind.as_deref();
    match kind.and_then(words) {
        Some((now, done)) => match tool.status {
            ToolStatus::Completed => said(&["\u{2713}", done, &subject]),
            ToolStatus::Failed => said(&["\u{2715}", now, &subject, "failed"]),
            ToolStatus::Pending => said(&["Waiting:", now, &subject]),
            ToolStatus::InProgress => said(&[now, &subject]),
            ToolStatus::Cancelled => said(&["Cancelled:", now, &subject]),
            // A status a later engine adds: nothing is claimed about the call.
            ToolStatus::Unknown => subject,
        },
        None => {
            let named = if subject.is_empty() {
                kind.unwrap_or("tool").to_owned()
            } else {
                subject
            };
            match tool.status {
                ToolStatus::Pending => format!("Waiting: {named}"),
                ToolStatus::InProgress => format!("Running {named}"),
                ToolStatus::Completed => format!("Done: {named}"),
                ToolStatus::Failed => format!("Failed: {named}"),
                ToolStatus::Cancelled => format!("Cancelled: {named}"),
                ToolStatus::Unknown => named,
            }
        }
    }
}

/// The lines a call added and removed, from the diffs its content carries; none when it carries no
/// diff, and none when any of its diffs is too long to read (`permission_preview`): a count is
/// never told of some of the diffs as if it were of all. A replica keeps only these two numbers of
/// the content (`kept_counts`), so they are also read from what that leaves.
pub fn diff_counts(tool: &ToolCall) -> Option<(usize, usize)> {
    let content = tool.content.as_ref()?;
    if let (Some(added), Some(removed)) = (content["added"].as_u64(), content["removed"].as_u64()) {
        return Some((added as usize, removed as usize));
    }
    let items = content.as_array()?;
    let mut counts: Option<(usize, usize)> = None;
    for item in items.iter().filter(|item| item["type"] == "diff") {
        let change = PermissionFileChange {
            path: item["path"].as_str().unwrap_or_default().to_owned(),
            old_text: item["oldText"].as_str().map(str::to_owned),
            new_text: item["newText"].as_str().unwrap_or_default().to_owned(),
        };
        let shown = permission_preview::preview(&change);
        if shown.unavailable {
            return None;
        }
        let (added, removed) =
            shown
                .rows
                .iter()
                .fold((0, 0), |(added, removed), row| match row.kind {
                    Kind::Added => (added + 1, removed),
                    Kind::Removed => (added, removed + 1),
                });
        let (all_added, all_removed) = counts.unwrap_or_default();
        counts = Some((all_added + added, all_removed + removed));
    }
    counts
}

/// What a replica keeps of a call's content once it has let go of the diffs: the lines they added
/// and removed, or nothing when there were none.
pub fn kept_counts(tool: &ToolCall) -> Option<serde_json::Value> {
    diff_counts(tool)
        .map(|(added, removed)| serde_json::json!({"added": added, "removed": removed}))
}

/// A call as the row of the transcript tells it: the kind as a word, what it works on, and the
/// "+3 -0" of its diff.
pub struct Line {
    pub kind: Option<String>,
    pub subject: String,
    pub diff: Option<(usize, usize)>,
}

pub fn line(tool: &ToolCall, root: Option<&Path>) -> Line {
    Line {
        kind: tool
            .kind
            .as_deref()
            .filter(|kind| !kind.is_empty())
            .map(str::to_owned),
        subject: subject(tool, root),
        diff: diff_counts(tool),
    }
}

impl Line {
    /// The row's text after the kind: the subject, and the diff's counts when there is a diff.
    pub fn detail(&self) -> String {
        match self.diff {
            Some((added, removed)) => format!("{} \u{b7} +{added} -{removed}", self.subject),
            None => self.subject.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool(title: &str, kind: &str) -> ToolCall {
        ToolCall {
            tool_call_id: "t".into(),
            title: title.into(),
            kind: Some(kind.into()),
            status: ToolStatus::Completed,
            content: None,
            locations: Vec::new(),
            raw_input: None,
            raw_output: None,
        }
    }

    #[test]
    fn a_command_names_a_path_of_the_workspace_relative_to_it() {
        let root = Path::new("/home/p/demo");
        let read = tool("cat /home/p/demo/src/a.py", "execute");
        assert_eq!(line(&read, Some(root)).subject, "cat src/a.py");
        assert_eq!(line(&read, None).subject, "cat /home/p/demo/src/a.py");
        let search = tool("Search /home/p/demo", "search");
        assert_eq!(line(&search, Some(root)).subject, "Search .");
    }
}
