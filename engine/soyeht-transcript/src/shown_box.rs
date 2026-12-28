//! An input line drawn in a box, read as the bare line [`ShownPrompt`](crate::ShownPrompt) knows.

/// The box a program draws around its input line. Nothing but the box tells the line from what the
/// person sent before, which is drawn with the same edge, and lists and dialogs are drawn over the
/// screen with the box still on it: the cursor tells who takes the keys.
///
/// ```text
///   ┃
///   ┃  the input line
///   ┃
///   ┃  Agent · model
///   ╹▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀
///   a footer
/// ```
pub struct ShownBox {
    /// The left edge.
    pub edge: char,
    /// The corner the last row starts with, and what the rest of that row is made of.
    pub close: (char, char),
    /// What stands between the names in the row over the last one, while the line takes a prompt.
    pub names: &'static str,
    /// How the text starts that stands in an empty line.
    pub placeholder: &'static str,
}

impl ShownBox {
    /// The screen as a prompt with no box draws it: the row of the line after `mark`, its further
    /// rows indented, and the footer. Without the box, or with the `cursor` (row and column)
    /// outside its line, no row starts with the mark.
    pub fn opened(&self, rows: &[String], mark: char, cursor: Option<(u16, u16)>) -> Vec<String> {
        cursor
            .and_then(|(row, column)| self.line(rows, mark, (row.into(), column.into())))
            .unwrap_or_else(|| rows.iter().map(|row| format!(" {row}")).collect())
    }

    fn line(&self, rows: &[String], mark: char, cursor: (usize, usize)) -> Option<Vec<String>> {
        let (corner, side) = self.close;
        let close = rows
            .iter()
            .rposition(|row| row.trim_start().starts_with(corner))?;
        let left = rows[close].chars().position(|cell| cell == corner)?;
        let after = rows[close].chars().skip(left + 1);
        let width = after.take_while(|cell| *cell == side).count();
        // What the box holds in a row, without what stands beside it.
        let held = |row: &String| {
            let mut cells = row.chars().skip(left);
            (cells.next() == Some(self.edge)).then(|| cells.take(width).collect::<String>())
        };
        let list = |held: &String| held.trim_end().ends_with(self.edge);
        let over = rows[..close]
            .iter()
            .rposition(|row| held(row).is_none_or(|held| list(&held)));
        // A list over the line takes the Enter.
        if over.is_some_and(|at| held(&rows[at]).is_some()) {
            return None;
        }
        let top = over.map_or(0, |at| at + 1);
        let inside: Vec<String> = rows[top..close].iter().filter_map(held).collect();
        let [first, line @ .., parted, names] = &inside[..] else {
            return None;
        };
        let blank = |row: &str| row.trim().is_empty();
        let at = cursor.0.checked_sub(top + 1)?;
        if !blank(first)
            || !blank(parted)
            || !names.contains(self.names)
            || at >= line.len()
            || cursor.1 <= left
        {
            return None;
        }
        let empty = line.len() == 1 && line[0].trim_start().starts_with(self.placeholder);
        let text = if empty { "" } else { line[0].trim() };
        let mut opened = vec![format!("{mark} {text}").trim_end().to_owned()];
        opened.extend(line[1..].iter().map(|row| row.trim_end().to_owned()));
        opened.push(String::new());
        let footer = rows[close + 1..].iter().filter(|row| !blank(row));
        opened.extend(footer.take(2).map(|row| format!("  {}", row.trim())));
        Some(opened)
    }
}
