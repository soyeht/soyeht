//! What the row of a tool call says about the files it touches: each path once, shortened to the
//! workspace folder, so a path the title names is not repeated by the locations under it.
//!
//! The adapters name the same file twice: the title carries it (an adapter may leave the leading
//! separator off) and so does the first location. A row that prints both draws the whole path of
//! the machine two times for one edit.

use soyeht_protocol::{ToolCall, ToolStatus};
use std::path::Path;

/// The word at the end of a tool call's row. A call that was running when its turn was cancelled
/// reads cancelled, never done; a status this build does not know shows no word, so the row never
/// claims that work is running or done.
pub fn status_word(status: &ToolStatus) -> &'static str {
    match status {
        ToolStatus::Pending => "pending",
        ToolStatus::InProgress => "\u{25cf} running",
        ToolStatus::Completed => "\u{2713} done",
        ToolStatus::Failed => "\u{2715} failed",
        ToolStatus::Cancelled => "\u{25a0} cancelled",
        ToolStatus::Unknown => "",
    }
}

/// The text of a tool row: the title and the locations that add something to it.
#[derive(Debug, PartialEq, Eq)]
pub struct ToolRowText {
    pub title: String,
    pub locations: Vec<String>,
}

/// The title and locations of `tool` as the row draws them. `root` is the folder of the
/// workspace; a path inside it is shown relative to it, and a path outside it as it is. A
/// location with no line that the title already names, or that is the workspace folder itself
/// (where a command ran), is left out; one with a line keeps the line, which the title does not
/// carry. The rule is `contracts/vectors/tool-rows.json`, which the Mac passes as well: it reads
/// slash and backslash as one on every system, so a path is compared as text, not as a `Path`.
pub fn row_text(tool: &ToolCall, root: Option<&Path>) -> ToolRowText {
    let root = root.map(|root| root.to_string_lossy());
    let root = root.as_deref();
    let title = root.map_or_else(
        || tool.title.clone(),
        |root| shorten_title(&tool.title, root),
    );
    let title_slashes = title.replace('\\', "/");
    let locations = tool
        .locations
        .iter()
        .filter_map(|location| {
            let path = relative(&location.path, root);
            match location.line {
                Some(line) => Some(format!("{path}:{}", u64::from(line) + 1)),
                None => (path != "." && !names(&title_slashes, &path.replace('\\', "/")))
                    .then_some(path),
            }
        })
        .collect();
    ToolRowText { title, locations }
}

/// The folder of the workspace written with slashes and no trailing one, or none when it has no
/// name (the root of the disk).
fn folder(root: &str) -> Option<String> {
    let slashes = root.replace('\\', "/");
    let name = slashes.trim_end_matches('/');
    (!name.is_empty()).then(|| name.to_owned())
}

/// `path` relative to `root` when it is inside it (written with `/`), else as it is.
fn relative(path: &str, root: Option<&str>) -> String {
    let Some(root) = root.and_then(folder) else {
        return path.to_owned();
    };
    let slashes = path.replace('\\', "/");
    match slashes.strip_prefix(root.as_str()) {
        Some("") => ".".to_owned(),
        Some(inside) if inside.starts_with('/') => match inside.trim_matches('/') {
            "" => ".".to_owned(),
            inside => inside.to_owned(),
        },
        _ => path.to_owned(),
    }
}

/// Whether `title` holds `path` as a whole word: not a piece of a longer path or name.
fn names(title: &str, path: &str) -> bool {
    title.match_indices(path).any(|(at, found)| {
        let before = title[..at].chars().next_back();
        let after = title[at + found.len()..].chars().next();
        before.is_none_or(is_break) && after.is_none_or(is_break)
    })
}

/// Where a path in a sentence starts or ends.
fn is_break(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '"' | '\'' | '`' | '(' | ')' | '[' | ']' | ',' | ';' | '='
        )
}

/// `title` with the folder of the workspace taken off each path that starts with it. An adapter
/// may write the folder without its leading separator, or with slashes where the folder has
/// backslashes, and a path that is the folder itself becomes `.`.
fn shorten_title(title: &str, root: &str) -> String {
    let whole = root.trim_end_matches(['/', '\\']);
    if folder(root).is_none() {
        return title.to_owned();
    }
    let bare = whole.trim_start_matches(['/', '\\']);
    let mut forms: Vec<String> = Vec::new();
    // The longer form first: the bare form is a part of it.
    for form in [whole, bare] {
        for written in [form.to_owned(), form.replace('\\', "/")] {
            if !forms.contains(&written) {
                forms.push(written);
            }
        }
    }
    forms
        .iter()
        .fold(title.to_owned(), |shown, form| strip_folder(&shown, form))
}

fn strip_folder(text: &str, folder: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    for (at, _) in text.match_indices(folder) {
        let after = at + folder.len();
        if at < done || !text[..at].chars().next_back().is_none_or(is_break) {
            continue;
        }
        let tail = &text[after..];
        let skip = match tail.strip_prefix(['/', '\\']) {
            // A path inside the folder: the folder and its separator go.
            Some(inside) if inside.chars().next().is_some_and(|c| !is_break(c)) => Some(("", 1)),
            Some(_) => None,
            // The folder itself.
            None if tail.chars().next().is_none_or(is_break) => Some((".", 0)),
            None => None,
        };
        if let Some((shown, separator)) = skip {
            out.push_str(&text[done..at]);
            out.push_str(shown);
            done = after + separator;
        }
    }
    out.push_str(&text[done..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{cases, text};
    use soyeht_protocol::ToolLocation;

    fn tool(title: &str, locations: &[(&str, Option<u32>)]) -> ToolCall {
        ToolCall {
            tool_call_id: "t".into(),
            title: title.into(),
            kind: Some("edit".into()),
            status: ToolStatus::Completed,
            content: None,
            locations: locations
                .iter()
                .map(|(path, line)| ToolLocation {
                    path: (*path).into(),
                    line: *line,
                })
                .collect(),
            raw_input: None,
            raw_output: None,
        }
    }

    /// The `statuses` of `contracts/vectors/tool-rows.json`, which the Mac client passes as well.
    #[test]
    fn every_status_ends_its_row_with_the_shared_word() {
        let statuses = cases("tool-rows", "statuses");
        assert_eq!(
            statuses.len(),
            5,
            "a status of the wire has no word in the vector"
        );
        for case in statuses {
            let status: ToolStatus = serde_json::from_value(case["status"].clone()).unwrap();
            assert_eq!(status_word(&status), text(&case["word"]));
        }
        assert_eq!(status_word(&ToolStatus::Unknown), "");
    }

    /// Every case of `contracts/vectors/tool-rows.json`, which the Mac client passes as well.
    #[test]
    fn every_shared_vector_draws_the_same_row() {
        let cases = cases("tool-rows", "cases");
        assert!(cases.len() > 20, "the vector file lost its cases");
        for case in cases {
            let name = text(&case["name"]);
            let locations: Vec<(&str, Option<u32>)> = case["locations"]
                .as_array()
                .unwrap()
                .iter()
                .map(|location| {
                    let line = location["line"]
                        .as_u64()
                        .map(|line| u32::try_from(line).unwrap());
                    (text(&location["path"]), line)
                })
                .collect();
            let call = tool(text(&case["title"]), &locations);
            let root = case["root"].as_str().map(Path::new);
            let shown = row_text(&call, root);
            let expected = &case["expected"];
            assert_eq!(shown.title, text(&expected["title"]), "{name}");
            assert_eq!(
                shown.locations,
                crate::testing::strings(&expected["locations"]),
                "{name}"
            );
        }
    }
}
