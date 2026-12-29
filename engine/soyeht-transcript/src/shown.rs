//! What each harness's dialog looks like on the terminal's screen, read from the real program (ADR
//! 0194), so that a key is typed only while the screen asks about the line the person was shown.
//!
//! Every shape shows one line: the command as one row, with nothing else in its place. A line that
//! wraps, is cut, scrolled out of the screen or drawn otherwise than it is (a tab, a control
//! character) is not shown, and its question has no answers.

use crate::shown_box::ShownBox;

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
    /// The input line is always drawn under a rule and over one. A program that draws no rules, or
    /// draws them only in later releases, is also known by what stands under a line with no rule
    /// over it: its further rows, which are indented, and its footer.
    pub ruled: bool,
    /// What the row of the input line reads while it holds nothing, with its placeholder. The
    /// row may also read as the mark alone: the engine takes faint text, a placeholder or a
    /// suggestion, out of the line before it reads it.
    pub empty: &'static str,
    /// The placeholder is bright black and not faint, and the engine takes that out too.
    pub grey: bool,
    /// The rows at the bottom of the screen where a dialog or a menu says it: more than two where a
    /// narrow screen wraps a status line under the menu's own, which wraps too.
    pub footer: usize,
    /// What the footer of a dialog or a menu says, in lower case.
    pub dialog: &'static [&'static str],
    /// What the screen says while a turn runs, in lower case.
    pub working: &'static [&'static str],
    /// The marks a row at the left edge starts with when it says a turn runs and ends in an
    /// ellipsis.
    pub spinner: &'static [char],
    /// The marks a row at the left edge starts with when it says a turn runs in the words of
    /// `working`.
    pub status: &'static [char],
    /// The box around the input line, of a program that draws one.
    pub boxed: Option<ShownBox>,
}

/// The rows at the bottom of a screen that a footer takes: a narrow one wraps onto two.
pub const FOOTER_ROWS: usize = 2;
/// The rows at the bottom of a screen where a program says a turn runs.
const WORKING_ROWS: usize = 8;

impl ShownPrompt {
    /// The rows of the input line, the one with the mark and the further ones of what it holds,
    /// when the screen (its rows, top first) shows the input prompt and no dialog or menu.
    pub fn input<'rows>(&self, rows: &'rows [String]) -> Option<&'rows [String]> {
        self.block(rows, 0)
    }

    /// As [`input`](Self::input), of a line that may hold `message`, whose blank lines part it.
    pub fn input_holding<'rows>(
        &self,
        rows: &'rows [String],
        message: &str,
    ) -> Option<&'rows [String]> {
        self.block(rows, breaks(message))
    }

    /// Whether the footer is that of a dialog or a menu.
    pub fn asks(&self, rows: &[String]) -> bool {
        let footer = bottom(rows, self.footer).join(" ").to_lowercase();
        self.dialog.iter().any(|said| footer.contains(said))
    }

    fn block<'rows>(&self, rows: &'rows [String], breaks: usize) -> Option<&'rows [String]> {
        if self.asks(rows) {
            return None;
        }
        let at = rows.iter().rposition(|row| row.starts_with(self.mark))?;
        let under_a_rule = at > 0 && prompt_rule(&rows[at - 1]);
        let end = if self.ruled || under_a_rule {
            ruled_around(rows, at)?
        } else {
            over_a_footer(rows, at, breaks)?
        };
        Some(&rows[at..end])
    }

    /// Whether a message may be pasted into the screen: it shows the input prompt, and the line
    /// does not read as a numbered choice, which is taken for the answer a dialog highlights.
    pub fn takes(&self, rows: &[String]) -> bool {
        self.input(rows)
            .is_some_and(|input| !self.numbered(&input[0]))
    }

    /// Whether the screen shows the input prompt with `message` pasted into it: a line that reads
    /// as a numbered choice is one only when it is the start of the message itself.
    pub fn holds(&self, rows: &[String], message: &str) -> bool {
        self.input_holding(rows, message).is_some_and(|input| {
            let held = self.after_mark(&input[0]);
            let first = message.lines().next().unwrap_or_default().trim_start();
            !self.numbered(&input[0]) || first.starts_with(held)
        })
    }

    /// Whether the input line holds nothing.
    pub fn bare(&self, rows: &[String]) -> bool {
        self.input(rows).is_some_and(|input| {
            let line = input[0].trim_end();
            (line == self.empty || line.chars().eq([self.mark]))
                && input[1..].iter().all(|row| row.trim().is_empty())
        })
    }

    /// Whether the input line is empty and nothing says a turn runs.
    pub fn rests(&self, rows: &[String]) -> bool {
        self.bare(rows) && !self.works(rows)
    }

    /// Whether the screen says a turn runs: a row at the left edge that starts as the program's
    /// own status does, or its words under the input line, whose own text (a message pasted into it)
    /// says nothing. What a reply says is indented.
    pub fn works(&self, rows: &[String]) -> bool {
        self.works_holding(rows, "")
    }

    /// As [`works`](Self::works), with a line that may hold `message`: rows that say so are its own,
    /// up to as many as it has such words.
    pub fn works_holding(&self, rows: &[String], message: &str) -> bool {
        let says = |row: &str| {
            let row = row.to_lowercase();
            self.working.iter().any(|said| row.contains(said))
        };
        let status = |row: &&String| {
            (row.starts_with(self.spinner) && row.contains('…'))
                || (row.starts_with(self.status) && says(row))
        };
        let line = rows.iter().rposition(|row| row.starts_with(self.mark));
        let under = line.is_some_and(|at| {
            // Under the rules, and with an empty line, no row is the message's.
            let ruled = ruled_around(rows, at);
            let message = if ruled.is_some() || self.bare(rows) {
                ""
            } else {
                message
            };
            let said = || {
                rows[ruled.unwrap_or(at + 1)..]
                    .iter()
                    .filter(|row| says(row))
            };
            let own = said().filter(|row| message.contains(row.trim())).count();
            let quoted = message.to_lowercase();
            let quoted = self
                .working
                .iter()
                .map(|words| quoted.matches(words).count());
            said().count() > own.min(quoted.sum())
        });
        under
            || rows
                .iter()
                .rev()
                .filter(|row| !row.trim().is_empty())
                .take(WORKING_ROWS)
                .any(|row| status(&row))
    }

    fn after_mark<'row>(&self, row: &'row str) -> &'row str {
        row.trim_start_matches(self.mark).trim()
    }

    /// Whether the row starts as an answer of a list does: its number and a dot.
    fn numbered(&self, row: &str) -> bool {
        let text = self.after_mark(row);
        let digits = text.chars().take_while(char::is_ascii_digit).count();
        digits > 0 && text[digits..].starts_with('.')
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

/// Where the input line at `at` ends, when it stands under a rule, with a rule under it and nothing
/// between the two but the further rows of the same line, which are blank or indented.
fn ruled_around(rows: &[String], at: usize) -> Option<usize> {
    let further = |row: &String| row.trim().is_empty() || row.starts_with("  ");
    let under = at + 1 + rows[at + 1..].iter().position(|row| !further(row))?;
    (at > 0 && prompt_rule(&rows[at - 1]) && prompt_rule(&rows[under])).then_some(under)
}

/// Whether the row is a rule around the input line. A program may write the name of the session into the one over its
/// input line.
fn prompt_rule(row: &str) -> bool {
    row.starts_with('─') && row.trim_end().ends_with('─')
}

/// Where the input line at `at` ends, when everything under it is blank or indented, and what a
/// blank row parts from the line is no more than the further parts of a message with `breaks` of
/// them and then the footer: history or a list drawn under a message the person sent before is not
/// the prompt.
fn over_a_footer(rows: &[String], at: usize, breaks: usize) -> Option<usize> {
    let below = &rows[at + 1..];
    let blank = |row: &String| row.trim().is_empty();
    if below.iter().any(|row| !blank(row) && !row.starts_with(' ')) {
        return None;
    }
    // The rows of each part under a blank one, as where it starts and how many it has.
    let mut parted: Vec<(usize, usize)> = Vec::new();
    for (index, row) in below.iter().enumerate() {
        if blank(row) || index == 0 || (parted.is_empty() && !below[..index].iter().any(blank)) {
            continue;
        }
        match parted.last_mut() {
            Some((start, count)) if *start + *count == index => *count += 1,
            _ => parted.push((index, 1)),
        }
    }
    let footer = match parted.len() {
        parts if parts <= breaks => None,
        parts if parts == breaks + 1 => Some(parted[breaks]).filter(|part| part.1 <= FOOTER_ROWS),
        _ => return None,
    };
    if parted.len() > breaks && footer.is_none() {
        return None;
    }
    let end = footer.map_or(below.len(), |(start, _)| start);
    let held = below[..end].iter().rposition(|row| !blank(row));
    Some(at + 1 + held.map_or(0, |last| last + 1))
}

/// How many times blank lines part `message`.
fn breaks(message: &str) -> usize {
    let blank: Vec<bool> = message.lines().map(|line| line.trim().is_empty()).collect();
    blank.windows(2).filter(|two| !two[0] && two[1]).count()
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
