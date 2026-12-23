//! What a harness's dialog looks like on the terminal's screen, read from the real program (ADR
//! 0194), so that a key is typed only while the screen asks about the line the person was shown.
//!
//! The dialog is a box: a header that names the tool and the line, an inner box with the line, the
//! question, and the numbered answers.
//!
//! ```text
//! │ ? Shell  touch ./probe-a                  1 of 2 │
//! │ ╭──────────────────────────────────────────────╮ │
//! │ │ touch ./probe-a                              │ │
//! │ ╰──────────────────────────────────────────────╯ │
//! │ Allow execution of [Shell]?                      │
//! │                                                  │
//! │ ● 1. Allow once                                  │
//! ```

/// How one harness draws its dialog.
pub struct ShownDialog {
    /// What the header of the dialog of the tool starts with.
    pub header: &'static str,
    /// The line under the box of the command.
    pub question: &'static str,
    /// The first answer of the list, without the mark of the selected one.
    pub allow: &'static str,
}

impl ShownDialog {
    /// Whether the screen (its rows, top first) shows this dialog for exactly `line`: the header
    /// holds the line and nothing after it (a dialog that is one of several says "1 of 2" there,
    /// and a line too long is cut with "…"), the box holds it as one row (a line that wraps cannot
    /// be told from another that wraps to the same rows), and the question and the first answer
    /// follow it. The lowest such question of the screen is the one the harness waits on: what it
    /// printed before is above it.
    pub fn shows(&self, rows: &[String], line: &str) -> bool {
        let line = line.trim_end();
        let rows: Vec<&str> = rows.iter().map(|row| inside(row).unwrap_or("")).collect();
        let Some(at) = rows.iter().rposition(|row| *row == self.question) else {
            return false;
        };
        let answered = rows[at + 1..]
            .iter()
            .find(|row| !row.is_empty())
            .is_some_and(|row| row.trim_start_matches(['●', ' ']) == self.allow);
        let Some(&[header, top, shown, bottom]) = at.checked_sub(4).map(|start| &rows[start..at])
        else {
            return false;
        };
        answered
            && !line.is_empty()
            && header.strip_prefix(self.header).map(str::trim) == Some(line)
            && is_border(top, '╭', '╮')
            && inside(shown) == Some(line)
            && is_border(bottom, '╰', '╯')
    }
}

/// What a row of a box holds between its sides.
fn inside(row: &str) -> Option<&str> {
    Some(
        row.trim_end()
            .strip_prefix("│ ")?
            .strip_suffix('│')?
            .trim_end(),
    )
}

fn is_border(row: &str, left: char, right: char) -> bool {
    row.strip_prefix(left)
        .and_then(|rest| rest.strip_suffix(right))
        .is_some_and(|middle| !middle.is_empty() && middle.chars().all(|c| c == '─'))
}
