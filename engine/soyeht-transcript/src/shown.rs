//! What each harness's dialog looks like on the terminal's screen, read from the real program (ADR
//! 0194), so that a key is typed only while the screen asks about the line the person was shown.
//!
//! Every shape shows one line: the command as one row, with nothing else in its place. A line that
//! wraps, is cut, scrolled out of the screen or drawn otherwise than it is (a tab, a control
//! character) is not shown, and its question has no answers.

/// The shape of one harness's dialog. A row is compared without its trailing U+0020.
pub enum ShownDialog {
    /// A box with the tool and the line in its header, and the line again in a box of its own.
    ///
    /// ```text
    /// ╭──────────────────────────────────────────────────╮
    /// │ ? Shell  touch ./probe-a                         │
    /// │ ╭──────────────────────────────────────────────╮ │
    /// │ │ touch ./probe-a                              │ │
    /// │ ╰──────────────────────────────────────────────╯ │
    /// │ Allow execution of [Shell]?                      │
    /// │                                                  │
    /// │ ● 1. Allow once                                  │
    /// ```
    Boxed {
        /// What the header of the dialog of the tool starts with.
        header: &'static str,
        /// The line under the box of the command.
        question: &'static str,
        /// The first answer of the list, without the mark of the selected one.
        allow: &'static str,
    },
    /// The line between two dashed rules, under a title, above the question, at the bottom of the
    /// screen.
    ///
    /// ```text
    /// ────────────────────────
    ///  Bash command
    ///  what it is for
    /// ╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌
    ///  touch ./probe-a
    /// ╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌
    ///  Do you want to proceed?
    ///  ❯ 1. Yes
    ///    2. No
    ///  tab to amend · esc to cancel
    /// ```
    Ruled {
        /// What the row under the dialog's top rule starts with.
        title: &'static str,
        /// The row above the answers.
        question: &'static str,
        /// The first answer of the list, without the mark of the selected one.
        allow: &'static str,
        /// How the last row of the dialog starts and ends.
        footer: (&'static str, &'static str),
    },
    /// The line after a shell's mark, alone between blank rows, above the answers, at the bottom
    /// of the screen, with nothing between the title and it but what the dialog puts there.
    ///
    /// ```text
    ///   Would you like to run the following command?
    ///
    ///   Reason: what it is for
    ///
    ///   $ touch ./probe-a
    ///
    /// › 1. Yes, proceed (y)
    ///   2. No (esc)
    ///
    ///   Press enter to confirm or esc to cancel
    /// ```
    Listed {
        /// The row that opens the dialog.
        title: &'static str,
        /// The blocks of rows the dialog may put between its title and the command, in their
        /// order, by how the first row of each starts. One blank row follows each.
        above: &'static [&'static str],
        /// What the row of the command starts with, before the line.
        mark: &'static str,
        /// The first answer of the list, without the mark of the selected one.
        allow: &'static str,
        /// The last row of the dialog.
        footer: &'static str,
    },
}

impl ShownDialog {
    /// Whether the screen (its rows, top first) shows this dialog for exactly `line`.
    pub fn shows(&self, rows: &[String], line: &str) -> bool {
        let line = line.trim_end_matches(' ');
        if line.is_empty() {
            return false;
        }
        let rows: Vec<&str> = rows.iter().map(|row| row.trim_end_matches(' ')).collect();
        let shown = match *self {
            Self::Boxed {
                header,
                question,
                allow,
            } => boxed(&rows, line, header, question, allow),
            Self::Ruled {
                title,
                question,
                allow,
                footer,
            } => ruled(&rows, line, title, question, allow, footer),
            Self::Listed {
                title,
                above,
                mark,
                allow,
                footer,
            } => listed(&rows, line, (title, above), mark, allow, footer),
        };
        shown.is_some()
    }
}

/// What a harness's screen looks like when it waits at its input prompt with no dialog up, read
/// from the real program (ADR 0194), so that a message is typed only there. A row is compared
/// without its trailing blanks.
pub struct ShownPrompt {
    /// What the row of the input line starts with, at the left edge. The answers of a dialog
    /// start with it too in some programs, so the last such row is read.
    pub mark: char,
    /// The input line is drawn under a rule and over one.
    pub ruled: bool,
    /// What the row of the input line reads while it holds nothing.
    pub empty: &'static str,
    /// What the footer of a dialog or a menu says, in lower case.
    pub dialog: &'static [&'static str],
    /// What the screen says while a turn runs, in lower case.
    pub working: &'static [&'static str],
    /// The marks a row that says a turn runs starts with, when it ends in an ellipsis.
    pub spinner: &'static [char],
}

/// The rows at the bottom of a screen that a footer takes: a narrow one wraps onto two.
const FOOTER_ROWS: usize = 2;
/// The rows at the bottom of a screen where a program says a turn runs.
const WORKING_ROWS: usize = 8;

impl ShownPrompt {
    /// Whether the screen (its rows, top first) shows the input prompt and no dialog or menu: a
    /// message may be pasted there. A line that reads as a numbered choice is taken for the answer
    /// a dialog highlights.
    pub fn takes(&self, rows: &[String]) -> bool {
        self.line(rows)
            .is_some_and(|line| !numbered(line.trim_start_matches(self.mark).trim_start()))
    }

    /// Whether the screen still shows the input prompt once a message was pasted into it: the line
    /// holds that message, which may well start with a number.
    pub fn holds(&self, rows: &[String]) -> bool {
        self.line(rows).is_some()
    }

    /// Whether the input line is empty and nothing says a turn runs.
    pub fn rests(&self, rows: &[String]) -> bool {
        self.line(rows) == Some(self.empty) && !self.works(rows)
    }

    /// The row of the input line, when the screen shows it and no footer of a dialog.
    fn line<'rows>(&self, rows: &'rows [String]) -> Option<&'rows str> {
        let footer = bottom(rows, FOOTER_ROWS).join(" ");
        let footer = footer.to_lowercase();
        if self.dialog.iter().any(|said| footer.contains(said)) {
            return None;
        }
        let at = rows.iter().rposition(|row| row.starts_with(self.mark))?;
        if self.ruled && !ruled_around(rows, at) {
            return None;
        }
        Some(rows[at].trim_end())
    }

    fn works(&self, rows: &[String]) -> bool {
        bottom(rows, WORKING_ROWS).iter().any(|row| {
            let row = row.to_lowercase();
            self.working.iter().any(|said| row.contains(said))
                || (row.starts_with(self.spinner) && row.contains('…'))
        })
    }
}

/// The last `count` rows of a screen that are not blank, top first, without the blanks around each.
fn bottom(rows: &[String], count: usize) -> Vec<&str> {
    let mut last: Vec<&str> = rows
        .iter()
        .rev()
        .map(|row| row.trim())
        .filter(|row| !row.is_empty())
        .take(count)
        .collect();
    last.reverse();
    last
}

/// Whether a text starts as an answer of a list does: its number and a dot.
fn numbered(text: &str) -> bool {
    let digits = text.chars().take_while(char::is_ascii_digit).count();
    digits > 0 && text[digits..].starts_with('.')
}

/// Whether the row `at` stands under a rule, with a rule under it and nothing between the two but
/// the further rows of the same line, which are blank or indented.
fn ruled_around(rows: &[String], at: usize) -> bool {
    // A program may write the name of the session into the rule over its input line.
    let rule = |row: &str| row.starts_with('─') && row.trim_end().ends_with('─');
    let further = |row: &&String| row.trim().is_empty() || row.starts_with("  ");
    let under = rows[at + 1..].iter().find(|row| !further(row));
    at > 0 && rule(&rows[at - 1]) && under.is_some_and(|row| rule(row))
}

/// The lowest question of the screen is the one the harness waits on: what it printed before is
/// above it. The header holds the line and nothing after it (a dialog that is one of several says
/// "1 of 2" there, and a line too long is cut with "…"), under the top of the dialog's own box, the
/// inner box holds it as one row, and the question and the first answer follow.
fn boxed(rows: &[&str], line: &str, header: &str, question: &str, allow: &str) -> Option<()> {
    let held: Vec<&str> = rows.iter().map(|row| inside(row).unwrap_or("")).collect();
    let at = held.iter().rposition(|row| *row == question)?;
    let first = held[at + 1..].iter().find(|row| !row.is_empty())?;
    let start = at.checked_sub(4)?;
    let outer = rows[start.checked_sub(1)?];
    let &[named, top, shown, bottom] = &held[start..at] else {
        return None;
    };
    // The dialog's box goes on from the first answer to its close, and nothing below the close
    // is a dialog of its own: notices and warnings stand there.
    let from = at + 1 + held[at + 1..].iter().position(|row| !row.is_empty())?;
    let close = from
        + rows[from..]
            .iter()
            .position(|row| is_border(row, '╰', '╯'))?;
    let another =
        |row: &&str| row.contains('●') || inside(row).is_some_and(|held| held.starts_with("? "));
    if rows[from..close].iter().any(|row| inside(row).is_none())
        || rows[close + 1..].iter().any(another)
    {
        return None;
    }
    (first.trim_start_matches(['●', ' ']) == allow
        && is_border(outer, '╭', '╮')
        && named.strip_prefix(header).map(str::trim) == Some(line)
        && is_border(top, '╭', '╮')
        && inside(shown) == Some(line)
        && is_border(bottom, '╰', '╯'))
    .then_some(())
}

/// Read from the bottom up: what the harness's model writes (a description, a reply) is above the
/// parts it is compared with. A rule is a row of its character from the first column, which an
/// indented text cannot draw.
fn ruled(
    rows: &[&str],
    line: &str,
    title: &str,
    question: &str,
    allow: &str,
    (starts, ends): (&str, &str),
) -> Option<()> {
    let end = rows.iter().rposition(|row| !row.is_empty())?;
    let footer = rows[end].trim_start_matches(' ');
    if !(footer.starts_with(starts) && footer.ends_with(ends)) {
        return None;
    }
    let first = rows[..end]
        .iter()
        .rposition(|row| row.trim_start_matches([' ', '❯']) == allow)?;
    let asked = rows[..first].iter().rposition(|row| !row.is_empty())?;
    if rows[asked].trim_start_matches(' ') != question {
        return None;
    }
    // Between the command and the question a program may say what it warns about.
    let under = rows[..asked].iter().rposition(|row| is_rule(row, '╌'))?;
    let shown = under.checked_sub(1)?;
    let over = shown.checked_sub(1)?;
    if rows[shown].strip_prefix(' ') != Some(line) || !is_rule(rows[over], '╌') {
        return None;
    }
    let top = rows[..over].iter().rposition(|row| is_rule(row, '─'))?;
    rows[top + 1]
        .trim_start_matches(' ')
        .starts_with(title)
        .then_some(())
}

/// Read from the bottom up to the command, and from the topmost title down to it: the row of the
/// command is the last one above the answers and alone between blank rows, and between it and the
/// title stand only the blocks the dialog itself puts there. A longer command than the one told
/// starts in that place, whatever its last line reads: the program draws the mark alone on an
/// empty first line. A title drawn above the dialog's own, in a reply or in a command, leaves
/// rows in between and offers nothing.
fn listed(
    rows: &[&str],
    line: &str,
    (title, above): (&str, &[&str]),
    mark: &str,
    allow: &str,
    footer: &str,
) -> Option<()> {
    let end = rows.iter().rposition(|row| !row.is_empty())?;
    if rows[end].trim_start_matches(' ') != footer {
        return None;
    }
    let first = rows[..end]
        .iter()
        .rposition(|row| row.trim_start_matches([' ', '›']) == allow)?;
    let shown = rows[..first].iter().rposition(|row| !row.is_empty())?;
    if rows[shown].trim_start_matches(' ').strip_prefix(mark) != Some(line) {
        return None;
    }
    let opened = rows[..shown]
        .iter()
        .position(|row| row.trim_start_matches(' ') == title)?;
    // The program leaves a blank row above its title and one below it.
    if !(rows[opened.checked_sub(1)?].is_empty() && rows.get(opened + 1)?.is_empty()) {
        return None;
    }
    let mut at = opened + 2;
    for start in above {
        if rows.get(at)?.trim_start_matches(' ').starts_with(start) {
            let length = rows[at..].iter().position(|row| row.is_empty())?;
            // The program ends each block with a blank row. A row in one that starts as a command
            // does is not taken for part of it.
            let command = |row: &&str| row.trim_start_matches(' ').starts_with(mark.trim_end());
            if rows[at..at + length].iter().any(command) {
                return None;
            }
            at += length + 1;
        }
    }
    (at == shown).then_some(())
}

/// What a row of a box holds between its sides.
fn inside(row: &str) -> Option<&str> {
    Some(
        row.strip_prefix("│ ")?
            .strip_suffix('│')?
            .trim_end_matches(' '),
    )
}

fn is_border(row: &str, left: char, right: char) -> bool {
    row.strip_prefix(left)
        .and_then(|rest| rest.strip_suffix(right))
        .is_some_and(|middle| is_rule(middle, '─'))
}

fn is_rule(row: &str, of: char) -> bool {
    !row.is_empty() && row.chars().all(|c| c == of)
}
