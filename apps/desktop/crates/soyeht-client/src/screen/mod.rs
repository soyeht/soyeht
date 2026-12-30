//! The screen of one terminal pane. The engine streams raw terminal bytes, exactly as it does
//! to the Mac client; this type turns them into styled rows a view can paint.

#[cfg(test)]
mod contained;
#[cfg(test)]
mod contained_reads;
mod lines;
pub mod links;
#[cfg(test)]
mod minimum;
pub mod mouse;
mod pointer;
mod reflow;
mod replay;
pub mod selection;
pub mod settle;

use lines::Lines;
use soyeht_platform::{crash, log};
use soyeht_protocol::client_policy;
use std::cell::Cell;

/// Lines of history kept per terminal on the client.
const SCROLLBACK_LINES: usize = client_policy::TERMINAL_SCROLLBACK_LINES;

/// The smallest screen a pane gets. vt100 0.16 panics when it wraps a line, or draws a wide
/// character, on a screen of one row or one column (it subtracts from the row it left, and from
/// the width of the character); the fork this client builds with (ADR 0144) does not. The minimum
/// stays, so that every screen holds a wide character and a wrapped line: a pane the engine holds
/// smaller than this, such as one of eight stacked in a column, gets a screen of this size, the
/// view draws the rows and columns that fit, and the engine is told this size too, so that the
/// shell and the screen agree.
pub const MIN_ROWS: u16 = 2;
pub const MIN_COLUMNS: u16 = 2;

/// The bytes that move the cursor to the next line: line feed, vertical tab and form feed.
const LINE_FEEDS: [u8; 3] = [b'\n', 0x0b, 0x0c];

/// How much of its opacity dim text loses: it keeps its hue (every client paints it so).
pub const DIM_OPACITY: f32 = 0.7;

/// The color of an indexed cell color beyond the sixteen ANSI slots, which a theme sets: xterm's
/// 6x6x6 cube and its grayscale ramp, which every program expects and no theme changes. `None` for
/// one of the sixteen. The result is `0xRRGGBB`.
pub fn xterm_color(index: u8) -> Option<u32> {
    match index {
        0..=15 => None,
        16..=231 => {
            let cube = u32::from(index - 16);
            let level = |step: u32| if step == 0 { 0 } else { 55 + 40 * step };
            Some(level(cube / 36) << 16 | level(cube / 6 % 6) << 8 | level(cube % 6))
        }
        232..=255 => {
            let gray = 8 + 10 * u32::from(index - 232);
            Some(gray << 16 | gray << 8 | gray)
        }
    }
}

/// A cell color before a theme gives it a value. `DefaultFg` and `DefaultBg` stay distinct so
/// reverse video can swap them without the view guessing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellColor {
    DefaultFg,
    DefaultBg,
    /// One of the 256 indexed colors; the first 16 come from the theme's ANSI slots.
    Indexed(u8),
    Rgb(u8, u8, u8),
}

/// Consecutive cells that share one style.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub column: u16,
    /// Width in terminal columns (wide characters count twice).
    pub columns: u16,
    /// Drawn with its glyphs' natural advance rather than a forced 1-column grid (wide
    /// characters and cells with combining marks).
    pub natural: bool,
    pub text: String,
    pub fg: CellColor,
    pub bg: CellColor,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub dim: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cursor {
    pub row: u16,
    pub column: u16,
}

pub struct TerminalScreen {
    parser: vt100::Parser,
    /// The part of a line the wheel has moved that is too small to scroll yet.
    scroll_remainder: f32,
    /// What the person has selected, if anything.
    selection: Option<selection::Selection>,
    /// The lines above the live screen, counted lazily when a scroll, selection or link needs it.
    history: Option<usize>,
    /// What a narrower screen cut from the cursor's line, until something is written to it.
    cut: Option<reflow::Cut>,
    /// A replay with output of another size, until all of it is here and a view shows it.
    held: replay::Held,
    /// Whether the parser has already panicked on this screen, so that a program that repeats the
    /// bytes which did it is logged once and not on every write.
    parser_failed: Cell<bool>,
    /// Whether a read of the parser panicked and the screen has not been started again. A read
    /// cannot start it again (it borrows the screen), so it shows nothing until the next write,
    /// resize or scroll does.
    damaged: Cell<bool>,
    /// A test makes the parser's work panic in the call of `contained` that comes after this many
    /// more.
    #[cfg(test)]
    fault_after: Cell<Option<usize>>,
}

/// What a change of size does with the screen of a program that draws all of it.
#[derive(Clone, Copy)]
enum Alternate {
    /// The program learns the size and draws it again.
    Cleared,
    /// The program is not told of the size, so what it drew stays, cut where it does not fit.
    Kept,
}

/// The label a contained parser panic logs under; the payload of a panic can carry output text.
struct ParserPanic;

impl log::Failure for ParserPanic {
    fn failure_kind(&self) -> String {
        "Panic".to_owned()
    }
}

impl TerminalScreen {
    /// The size a screen takes for a view of `rows` by `cols`: never below the parser's minimum.
    pub fn fitted(rows: u16, cols: u16) -> (u16, u16) {
        (rows.max(MIN_ROWS), cols.max(MIN_COLUMNS))
    }

    pub fn new(rows: u16, cols: u16) -> Self {
        let (rows, cols) = Self::fitted(rows, cols);
        Self::around(vt100::Parser::new(rows, cols, SCROLLBACK_LINES))
    }

    fn around(parser: vt100::Parser) -> Self {
        Self {
            parser,
            scroll_remainder: 0.0,
            selection: None,
            history: Some(0),
            cut: None,
            held: replay::Held::default(),
            parser_failed: Cell::new(false),
            damaged: Cell::new(false),
            #[cfg(test)]
            fault_after: Cell::new(None),
        }
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        if !self.hold(bytes) {
            self.feed_now(bytes);
        }
    }

    fn feed_now(&mut self, bytes: &[u8]) {
        self.feed_with(bytes, |parser| parser.process(bytes));
    }

    /// `feed` with the work of the parser given, so that a test can make it panic.
    fn feed_with(&mut self, bytes: &[u8], process: impl FnOnce(&mut vt100::Parser)) {
        self.start_again_if_damaged();
        self.cut = None;
        // A line feed ends the selection, the rule of SwiftTerm (the Mac client's terminal): the
        // lines move, and what was chosen is no longer where it was drawn.
        if bytes.iter().any(|byte| LINE_FEEDS.contains(byte)) {
            self.selection = None;
        }
        let guard = self.selection_guard();
        let parser = &mut self.parser;
        // The bytes come from whatever runs in the pane, and the parser is code of a dependency:
        // a panic in it must cost this one screen its text, not the window and every pane in it.
        // `caught` tells the crash report hook so: this runs on the main thread, and a panic
        // there that is not caught would be taken for the window closing.
        if crash::caught(|| process(parser)).is_err() {
            let (rows, cols) = self.size();
            self.recover(rows, cols);
            return;
        }
        self.history = None;
        self.keep_selection_if_intact(guard);
    }

    /// Forgets everything shown, as a replay that starts from scratch requires.
    pub fn reset(&mut self) {
        self.held = replay::Held::default();
        let (rows, cols) = self.size();
        self.restart(rows, cols);
    }

    fn restart(&mut self, rows: u16, cols: u16) {
        self.parser = vt100::Parser::new(rows, cols, SCROLLBACK_LINES);
        self.selection = None;
        self.history = Some(0);
        self.cut = None;
        self.scroll_remainder = 0.0;
        self.damaged.set(false);
    }

    /// Fits the screen to a new size. The normal screen keeps its text and cuts the rows again
    /// at the new width (see `reflow`), also while a program is on the alternate screen, which
    /// draws itself again when it learns the size.
    pub fn resize(&mut self, rows: u16, cols: u16) {
        self.resize_with(rows, cols, Alternate::Cleared);
    }

    fn resize_with(&mut self, rows: u16, cols: u16, alternate: Alternate) {
        self.start_again_if_damaged();
        let (rows, cols) = Self::fitted(rows, cols);
        if (rows, cols) == self.size() {
            return;
        }
        // Always by `refit`, which reflows the text: the parser's own `set_size` cuts every row at
        // the new width and keeps nothing of what it cut.
        if crash::caught(|| self.refit(rows, cols, alternate)).is_err() {
            self.recover(rows, cols);
            return;
        }
        // The cells the selection names are not the same ones any more.
        self.selection = None;
        self.history = None;
    }

    /// Counts the lines above the live screen if output or a resize invalidated the count.
    pub fn ensure_history(&mut self) -> usize {
        if let Some(history) = self.history {
            return history;
        }
        let history = self.contained(0, |screen| Lines::new(&mut screen.parser).history());
        self.history = Some(history);
        history
    }

    /// Starts the screen again, empty, at `rows` by `cols` after the parser panicked. The shell
    /// draws its prompt again on the next write, and the pane keeps working. The first panic of a
    /// screen is logged.
    fn recover(&mut self, rows: u16, cols: u16) {
        self.log_parser_panic();
        let (rows, cols) = Self::fitted(rows, cols);
        self.restart(rows, cols);
    }

    fn log_parser_panic(&self) {
        if !self.parser_failed.replace(true) {
            log::failure("desktop.screen_parser_panicked", &ParserPanic);
        }
    }

    fn start_again_if_damaged(&mut self) {
        if self.damaged.get() {
            let (rows, cols) = self.size();
            self.recover(rows, cols);
        }
    }

    /// Runs a read or a move of the view that borrows the screen, with a panic of the parser in
    /// it costing this one screen its text, as a panic in `feed` does: the screen starts again
    /// and `fallback` is what the caller gets.
    fn contained<R>(&mut self, fallback: R, work: impl FnOnce(&mut Self) -> R) -> R {
        self.start_again_if_damaged();
        match crash::caught(|| {
            #[cfg(test)]
            self.fault_if_asked();
            work(self)
        }) {
            Ok(result) => result,
            Err(_payload) => {
                let (rows, cols) = self.size();
                self.recover(rows, cols);
                fallback
            }
        }
    }

    #[cfg(test)]
    fn fault_if_asked(&self) {
        match self.fault_after.get() {
            Some(0) => {
                self.fault_after.set(None);
                panic!("a parser with a bug");
            }
            Some(calls) => self.fault_after.set(Some(calls - 1)),
            None => {}
        }
    }

    /// Runs a read of the parser that cannot start the screen again, which it only borrows. A
    /// panic in it is logged once, and the screen shows nothing (`fallback`) until the next call
    /// that can start it again.
    fn read<R>(&self, fallback: R, work: impl FnOnce(&vt100::Parser) -> R) -> R {
        if self.damaged.get() {
            return fallback;
        }
        crash::caught(|| work(&self.parser)).unwrap_or_else(|_| {
            self.damaged.set(true);
            self.log_parser_panic();
            fallback
        })
    }

    /// Replaces the screen by the same one at the new size. The parser stays, so that output
    /// that is cut in the middle of a sequence goes on across the resize, and the pen and the
    /// place of a scrolled view stay too.
    fn refit(&mut self, rows: u16, cols: u16, kept: Alternate) {
        let screen = self.parser.screen();
        let alternate = screen.alternate_screen();
        let alt_pen = alternate.then(|| screen.attributes_formatted());
        let drawn = match kept {
            Alternate::Kept if alternate => reflow::rows_in_place(screen, rows, cols),
            _ => Vec::new(),
        };
        let mut old = vt100::Parser::new(1, 1, 0);
        std::mem::swap(old.screen_mut(), self.parser.screen_mut());
        if alternate {
            // The normal screen is what is kept; the program draws its own again.
            old.process(b"\x1b[?1049l");
        }
        let pen = old.screen().attributes_formatted();
        let view = old.screen().scrollback();
        let (mut next, cut) = reflow::rebuilt(&mut old, (rows, cols), self.cut.take());
        next.process(&pen);
        if let Some(alt_pen) = alt_pen {
            next.process(b"\x1b[?1049h");
            next.process(&drawn);
            next.process(&alt_pen);
        } else {
            next.screen_mut().set_scrollback(view);
        }
        std::mem::swap(self.parser.screen_mut(), next.screen_mut());
        self.cut = cut;
        self.scroll_remainder = 0.0;
    }

    /// `(rows, columns)`.
    pub fn size(&self) -> (u16, u16) {
        self.parser.screen().size()
    }

    /// Scrolls the view into history. Positive moves up toward older lines.
    pub fn scroll(&mut self, lines: i32) {
        self.contained((), |screen| {
            let screen = screen.parser.screen_mut();
            let current = i64::try_from(screen.scrollback()).unwrap_or(0);
            let target = (current + i64::from(lines)).max(0);
            screen.set_scrollback(usize::try_from(target).unwrap_or(0));
        });
    }

    /// Accumulates `lines` into the leftover wheel fraction and returns how many whole steps of
    /// `lines_per_step` lines it made, keeping the rest for the next call.
    pub fn take_scroll_steps(&mut self, lines: f32, lines_per_step: u8) -> i32 {
        if !lines.is_finite() {
            return 0;
        }
        let step = f32::from(lines_per_step.max(1));
        // What was left of a longer step makes no whole one of these.
        let total = self.scroll_remainder % step + lines;
        let steps = (total / step).trunc();
        if !steps.is_finite() {
            self.scroll_remainder = 0.0;
            return 0;
        }
        self.scroll_remainder = total - steps * step;
        steps as i32
    }

    /// Scrolls by a fractional number of lines, as a trackpad reports it. What does not make a
    /// whole line is kept for the next call, so slow scrolling still moves. Returns whether the
    /// view moved.
    pub fn scroll_by(&mut self, lines: f32) -> bool {
        let whole = self.take_scroll_steps(lines, 1);
        let before = self.read(0, |parser| parser.screen().scrollback());
        self.scroll(whole);
        self.read(0, |parser| parser.screen().scrollback()) != before
    }

    /// Scrolls history by `lines` (positive toward older lines). Returns how many lines were taken
    /// (the lines moved, or all of `lines` while a fraction is kept away from an edge) and whether
    /// the view moved.
    pub fn scroll_history(&mut self, lines: f32) -> (f32, bool) {
        self.start_again_if_damaged();
        if !lines.is_finite() || lines == 0.0 {
            return (0.0, false);
        }
        let before = self.read(0, |parser| parser.screen().scrollback());
        let history = if lines > 0.0 {
            self.ensure_history()
        } else {
            0
        };
        let at_edge = if lines > 0.0 {
            before >= history
        } else {
            before == 0
        };
        if at_edge {
            return (0.0, false);
        }
        let whole = self.take_scroll_steps(lines, 1);
        if whole != 0 {
            self.scroll(whole);
        }
        let after = self.read(0, |parser| parser.screen().scrollback());
        let moved = after as i64 - before as i64;
        let hit_edge = if lines > 0.0 {
            after >= history
        } else {
            after == 0
        };
        let consumed = if hit_edge {
            self.scroll_remainder = 0.0;
            let moved_f = moved as f32;
            if lines > 0.0 {
                moved_f.clamp(0.0, lines)
            } else {
                moved_f.clamp(lines, 0.0)
            }
        } else {
            lines
        };
        (consumed, after != before)
    }

    pub fn scroll_to_bottom(&mut self) {
        self.scroll_remainder = 0.0;
        self.contained((), |screen| screen.parser.screen_mut().set_scrollback(0));
    }

    pub fn scrolled_back(&self) -> bool {
        self.parser.screen().scrollback() > 0
    }

    /// The cursor, unless the program hid it or the view shows history.
    pub fn cursor(&self) -> Option<Cursor> {
        let screen = self.parser.screen();
        if screen.hide_cursor() || screen.scrollback() > 0 {
            return None;
        }
        let (row, mut column) = screen.cursor_position();
        if column > 0
            && screen
                .cell(row, column)
                .is_some_and(vt100::Cell::is_wide_continuation)
        {
            column -= 1;
        }
        Some(Cursor { row, column })
    }

    /// Where the cursor is, also while the program hides it or the view shows history: the place
    /// an input method's composition and candidate window belong at.
    pub fn cursor_cell(&self) -> Cursor {
        let (row, column) = self.parser.screen().cursor_position();
        Cursor { row, column }
    }

    /// Arrow keys send `ESC O` instead of `ESC [` while a program asks for it.
    pub fn application_cursor(&self) -> bool {
        self.parser.screen().application_cursor()
    }

    pub fn bracketed_paste(&self) -> bool {
        self.parser.screen().bracketed_paste()
    }

    /// Whether the program is on the alternate screen: a full-screen editor, pager or interface,
    /// which draws over the shell's screen and puts it back when it ends.
    pub fn alternate_screen(&self) -> bool {
        self.read(false, |parser| parser.screen().alternate_screen())
    }

    pub fn contents(&self) -> String {
        self.read(String::new(), |parser| parser.screen().contents())
    }

    /// The character in a cell, or a space when it is empty.
    pub fn text_at(&self, row: u16, column: u16) -> String {
        self.read(" ".to_owned(), |parser| {
            parser
                .screen()
                .cell(row, column)
                .filter(|cell| cell.has_contents())
                .map_or_else(|| " ".to_owned(), |cell| cell.contents().to_owned())
        })
    }

    /// How many columns the cell at `(row, column)` occupies (`2` for a wide character, else `1`).
    pub fn cell_columns(&self, row: u16, column: u16) -> u16 {
        self.read(1, |parser| {
            if parser
                .screen()
                .cell(row, column)
                .is_some_and(vt100::Cell::is_wide)
            {
                2
            } else {
                1
            }
        })
    }

    #[cfg(test)]
    pub fn row_runs(&self, row: u16) -> Vec<Run> {
        self.row_runs_within(row, u16::MAX)
    }

    /// The runs of a row as far as `limit` columns: what a view narrower than the screen shows
    /// while the screen waits for the size to settle.
    pub fn row_runs_within(&self, row: u16, limit: u16) -> Vec<Run> {
        self.read(Vec::new(), |parser| runs_of(parser.screen(), row, limit))
    }
}

/// The runs of a row of `screen`, as [`TerminalScreen::row_runs_within`].
fn runs_of(screen: &vt100::Screen, row: u16, limit: u16) -> Vec<Run> {
    let (_, cols) = screen.size();
    let cols = cols.min(limit);
    let mut runs: Vec<Run> = Vec::new();
    // A wide character or a cell with combining marks is a run of its own, so a painter that
    // places plain characters in one-column slots cannot shift what follows it.
    let mut after_natural = false;
    for column in 0..cols {
        let Some(cell) = screen.cell(row, column) else {
            continue;
        };
        if cell.is_wide_continuation() {
            continue;
        }
        let (mut fg, mut bg) = (
            color(cell.fgcolor(), CellColor::DefaultFg),
            color(cell.bgcolor(), CellColor::DefaultBg),
        );
        if cell.inverse() {
            std::mem::swap(&mut fg, &mut bg);
        }
        let width = if cell.is_wide() { 2 } else { 1 };
        if column + width > cols {
            break;
        }
        let text = if cell.has_contents() {
            cell.contents()
        } else {
            " "
        };
        let natural = width == 2 || text.chars().nth(1).is_some();
        let style = (
            fg,
            bg,
            cell.bold(),
            cell.italic(),
            cell.underline(),
            cell.dim(),
        );
        let joins_previous = !natural && !after_natural;
        after_natural = natural;
        if joins_previous
            && let Some(last) = runs.last_mut()
            && (
                last.fg,
                last.bg,
                last.bold,
                last.italic,
                last.underline,
                last.dim,
            ) == style
        {
            last.text.push_str(text);
            last.columns += width;
            continue;
        }
        runs.push(Run {
            column,
            columns: width,
            natural,
            text: text.to_owned(),
            fg,
            bg,
            bold: style.2,
            italic: style.3,
            underline: style.4,
            dim: style.5,
        });
    }
    runs
}

fn color(value: vt100::Color, default: CellColor) -> CellColor {
    match value {
        vt100::Color::Default => default,
        vt100::Color::Idx(index) => CellColor::Indexed(index),
        vt100::Color::Rgb(r, g, b) => CellColor::Rgb(r, g, b),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::screen;

    #[test]
    fn slow_scrolling_accumulates_fractions_until_a_line_moves() {
        let history: String = (0..30).map(|n| format!("line {n}\r\n")).collect();
        let mut screen = screen(5, 20, &history);
        for _ in 0..3 {
            assert!(!screen.scroll_by(0.3));
            assert!(!screen.scrolled_back());
        }
        assert!(screen.scroll_by(0.3));
        assert!(screen.scrolled_back());
        // 1.2 lines made one; the other 0.2 stays. Scrolling back down uses it up first.
        assert!(!screen.scroll_by(-0.3));
        assert!(screen.scroll_by(-1.0));
        assert!(!screen.scrolled_back());
    }

    #[test]
    fn scroll_history_reports_kept_fractions_and_stops_at_edges() {
        let history: String = (0..10).map(|n| format!("line {n}\r\n")).collect();
        let mut screen = screen(5, 20, &history);
        // Already at the live bottom: scrolling down takes nothing and leaves no remainder.
        assert_eq!(screen.scroll_history(-2.0), (0.0, false));
        assert_eq!(screen.scroll_history(0.4), (0.4, false));
        assert_eq!(screen.scroll_history(0.4), (0.4, false));
        assert_eq!(screen.scroll_history(0.4), (0.4, true));
        assert!(screen.scrolled_back());
        // Crossing back to the live bottom consumes only the 1 line in history, not all 5.
        assert_eq!(screen.scroll_history(-5.0), (-1.0, true));
        assert!(!screen.scrolled_back());
        assert_eq!(screen.scroll_history(-1.0), (0.0, false));
        // Reaching the top edge consumes only the lines that moved, and further scrolling takes 0.
        let (moved_to_top, changed) = screen.scroll_history(100.0);
        assert!(changed && moved_to_top > 0.0 && moved_to_top < 100.0);
        assert_eq!(screen.scroll_history(0.4), (0.0, false));
        assert_eq!(screen.scroll_history(5.0), (0.0, false));
    }

    #[test]
    fn wheel_steps_keep_the_leftover_for_the_next_event() {
        let mut screen = screen(5, 20, "");
        assert_eq!(screen.take_scroll_steps(1.0, 3), 0);
        assert_eq!(screen.take_scroll_steps(1.0, 3), 0);
        assert_eq!(screen.take_scroll_steps(1.0, 3), 1);
        assert_eq!(screen.take_scroll_steps(5.0, 3), 1);
        assert_eq!(screen.take_scroll_steps(1.0, 3), 1);
        assert_eq!(screen.take_scroll_steps(-3.0, 3), -1);
    }

    #[test]
    fn plain_text_is_one_default_styled_run() {
        let screen = screen(2, 10, "hello");
        let runs = screen.row_runs(0);
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].text, "hello     ");
        assert_eq!(
            (runs[0].fg, runs[0].bg),
            (CellColor::DefaultFg, CellColor::DefaultBg)
        );
        assert_eq!(screen.cursor(), Some(Cursor { row: 0, column: 5 }));
    }

    #[test]
    fn color_changes_split_runs_at_the_right_columns() {
        let screen = screen(1, 8, "ab\x1b[31mcd\x1b[0mef");
        let runs = screen.row_runs(0);
        let texts: Vec<_> = runs
            .iter()
            .map(|run| (run.column, run.text.as_str()))
            .collect();
        assert_eq!(texts, [(0, "ab"), (2, "cd"), (4, "ef  ")]);
        assert_eq!(runs[1].fg, CellColor::Indexed(1));
    }

    #[test]
    fn inverse_video_swaps_the_default_roles() {
        let screen = screen(1, 4, "\x1b[7mx");
        let first = &screen.row_runs(0)[0];
        assert_eq!(
            (first.fg, first.bg),
            (CellColor::DefaultBg, CellColor::DefaultFg)
        );
    }

    #[test]
    fn wide_characters_take_two_columns() {
        let screen = screen(1, 6, "a\u{4f60}b");
        let runs = screen.row_runs(0);
        let columns: u16 = runs.iter().map(|run| run.columns).sum();
        assert_eq!(columns, 6);
        let texts: Vec<_> = runs.iter().map(|run| run.text.as_str()).collect();
        assert_eq!(texts, ["a", "\u{4f60}", "b  "]);
        assert_eq!(screen.text_at(0, 1), "\u{4f60}");
        assert_eq!(screen.text_at(0, 5), " ");
    }

    #[test]
    fn combining_marks_and_wide_cells_are_isolated_natural_runs_with_wide_cursor() {
        let screen = screen(1, 10, "cafe\u{0301} \u{4f60}ok");
        let summary: Vec<_> = screen
            .row_runs(0)
            .into_iter()
            .map(|r| (r.column, r.columns, r.natural, r.text))
            .collect();
        assert_eq!(
            summary,
            [
                (0, 3, false, "caf".to_owned()),
                (3, 1, true, "e\u{0301}".to_owned()),
                (4, 1, false, " ".to_owned()),
                (5, 2, true, "\u{4f60}".to_owned()),
                (7, 3, false, "ok ".to_owned()),
            ]
        );
        assert_eq!(screen.cell_columns(0, 5), 2);
        assert_eq!(screen.cell_columns(0, 0), 1);
    }

    #[test]
    fn reset_clears_the_screen_and_keeps_the_size() {
        let mut screen = screen(3, 7, "abc\r\ndef");
        screen.reset();
        assert_eq!(screen.size(), (3, 7));
        assert!(screen.contents().trim().is_empty());
    }

    #[test]
    fn resize_changes_the_grid() {
        let mut screen = screen(3, 7, "abc");
        screen.resize(5, 20);
        assert_eq!(screen.size(), (5, 20));
    }

    #[test]
    fn scrolling_into_history_hides_the_cursor_and_returns_to_the_bottom() {
        let mut text = String::new();
        for line in 0..12 {
            text.push_str(&format!("line {line}\r\n"));
        }
        let mut screen = screen(4, 10, &text);
        assert!(screen.cursor().is_some());
        screen.scroll(3);
        assert!(screen.scrolled_back());
        assert!(screen.cursor().is_none());
        screen.scroll(-100);
        assert!(!screen.scrolled_back());
    }

    #[test]
    fn program_modes_are_reported() {
        let screen = screen(2, 10, "\x1b[?1h\x1b[?2004h");
        assert!(screen.application_cursor());
        assert!(screen.bracketed_paste());
    }

    #[test]
    fn cursor_on_second_half_of_wide_character_reports_its_first_column() {
        let moved = screen(2, 6, "a\u{4f60}b\x1b[1;3H");
        assert_eq!(moved.cursor(), Some(Cursor { row: 0, column: 1 }));
        assert_eq!(moved.cursor_cell(), Cursor { row: 0, column: 2 });
        let mut narrowed = screen(2, 10, "a\u{4f60}bcdef");
        narrowed.resize(2, 3);
        assert_eq!(narrowed.cursor(), Some(Cursor { row: 0, column: 1 }));
        assert_eq!(narrowed.cursor_cell(), Cursor { row: 0, column: 2 });
        narrowed.resize(2, 10);
        assert_eq!(narrowed.cursor(), Some(Cursor { row: 0, column: 8 }));
    }
}

#[cfg(test)]
mod xterm_tests {
    use super::xterm_color;

    #[test]
    fn the_sixteen_ansi_slots_are_the_themes_and_the_rest_are_xterms() {
        assert_eq!(xterm_color(0), None);
        assert_eq!(xterm_color(15), None);
        assert_eq!(xterm_color(16), Some(0x000000));
        assert_eq!(xterm_color(17), Some(0x00005F));
        assert_eq!(xterm_color(196), Some(0xFF0000));
        assert_eq!(xterm_color(231), Some(0xFFFFFF));
        assert_eq!(xterm_color(232), Some(0x080808));
        assert_eq!(xterm_color(255), Some(0xEEEEEE));
    }
}
