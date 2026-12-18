//! What the row of a tool call says about the files it touches: each path once, shortened to the
//! workspace folder, so a path the title names is not repeated by the locations under it.
//!
//! The adapters name the same file twice: the title carries it (an adapter may leave the leading
//! separator off) and so does the first location. A row that prints both draws the whole path of
//! the machine two times for one edit.

use soyeht_protocol::ToolCall;
use std::path::Path;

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
/// carry.
pub fn row_text(tool: &ToolCall, root: Option<&Path>) -> ToolRowText {
    let title = root.map_or_else(
        || tool.title.clone(),
        |root| shorten_title(&tool.title, root),
    );
    let locations = tool
        .locations
        .iter()
        .filter_map(|location| {
            let path = relative(&location.path, root);
            match location.line {
                Some(line) => Some(format!("{path}:{}", u64::from(line) + 1)),
                None => (path != "." && !names(&title, &path)).then_some(path),
            }
        })
        .collect();
    ToolRowText { title, locations }
}

/// `path` relative to `root` when it is inside it (written with `/`), else as it is.
fn relative(path: &str, root: Option<&Path>) -> String {
    let Some(root) = root else {
        return path.to_owned();
    };
    let Ok(inside) = Path::new(path).strip_prefix(root) else {
        return path.to_owned();
    };
    if inside.as_os_str().is_empty() {
        return ".".to_owned();
    }
    inside
        .components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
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
/// may write the folder without its leading separator, and a path that is the folder itself
/// becomes `.`.
fn shorten_title(title: &str, root: &Path) -> String {
    let root = root.to_string_lossy();
    let whole = root.trim_end_matches(['/', '\\']);
    if whole.is_empty() {
        return title.to_owned();
    }
    let bare = whole.trim_start_matches(['/', '\\']);
    let mut shown = title.to_owned();
    // The longer form first: the bare form is a part of it.
    for form in [whole, bare] {
        shown = strip_folder(&shown, form);
    }
    shown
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
    use soyeht_protocol::{ToolLocation, ToolStatus};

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

    const ROOT: &str = "/home/p/qa-sim/demo-project";

    #[test]
    fn an_edit_shows_its_file_once_relative_to_the_project() {
        let edit = tool(
            "home/p/qa-sim/demo-project/calc.py",
            &[("/home/p/qa-sim/demo-project/calc.py", None)],
        );
        let text = row_text(&edit, Some(Path::new(ROOT)));
        assert_eq!(text.title, "calc.py");
        assert!(text.locations.is_empty());
    }

    #[test]
    fn a_title_that_keeps_its_separator_is_shortened_too() {
        let read = tool(
            "Read /home/p/qa-sim/demo-project/src/a.py",
            &[("/home/p/qa-sim/demo-project/src/a.py", None)],
        );
        let text = row_text(&read, Some(Path::new(ROOT)));
        assert_eq!(text.title, "Read src/a.py");
        assert!(text.locations.is_empty());
    }

    #[test]
    fn a_location_with_a_line_keeps_the_line_counted_from_one() {
        let at = tool(
            "calc.py",
            &[("/home/p/qa-sim/demo-project/calc.py", Some(11))],
        );
        let text = row_text(&at, Some(Path::new(ROOT)));
        assert_eq!(text.locations, ["calc.py:12"]);
    }

    #[test]
    fn a_path_outside_the_project_is_shown_whole_and_a_location_the_title_lacks_is_kept() {
        let outside = tool("Read file", &[("/etc/hosts", None)]);
        let text = row_text(&outside, Some(Path::new(ROOT)));
        assert_eq!(text.title, "Read file");
        assert_eq!(text.locations, ["/etc/hosts"]);
    }

    #[test]
    fn the_project_folder_itself_is_a_dot_in_a_title_and_not_a_location() {
        let list = tool("home/p/qa-sim/demo-project", &[(ROOT, None)]);
        let text = row_text(&list, Some(Path::new(ROOT)));
        assert_eq!(text.title, ".");
        assert!(text.locations.is_empty());
        let ran = tool("ls", &[(ROOT, None)]);
        assert!(row_text(&ran, Some(Path::new(ROOT))).locations.is_empty());
    }

    #[test]
    fn a_folder_that_only_starts_the_same_is_not_the_project() {
        let other = tool("home/p/qa-sim/demo-project-2/a.py", &[]);
        let text = row_text(&other, Some(Path::new(ROOT)));
        assert_eq!(text.title, "home/p/qa-sim/demo-project-2/a.py");
    }

    #[test]
    fn with_no_workspace_the_row_says_what_the_agent_said() {
        let edit = tool("calc.py", &[("/home/p/x/calc.py", None)]);
        let text = row_text(&edit, None);
        assert_eq!(text.title, "calc.py");
        assert_eq!(text.locations, ["/home/p/x/calc.py"]);
    }

    #[test]
    fn a_location_is_not_dropped_for_being_a_piece_of_a_longer_name() {
        let near = tool(
            "Edit calc.py.bak",
            &[("/home/p/qa-sim/demo-project/calc.py", None)],
        );
        let text = row_text(&near, Some(Path::new(ROOT)));
        assert_eq!(text.locations, ["calc.py"]);
    }
}
