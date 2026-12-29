//! What a terminal of the pane's size shows after its newest output: copied under the Core lock at
//! the cost of a few shared pointers ([`Screen::look`]), and replayed off it ([`Look::rows`]).

use super::{LiveRecord, Screen};
use crate::errors;
use soyeht_platform::log::Line;
use soyeht_store::segments::Record;
use soyeht_transcript::ShownPrompt;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

/// The most output a look replays: many times what a harness writes to draw a screen.
const SHOWN_BYTES: usize = 256 * 1024;

/// What a look replays between two looks at the clock: a few dozen clears at most.
const SHOWN_SLICE: usize = 256;

/// The largest grid a look builds. Each clear and each scroll costs what the grid holds, and no
/// pane a person reads is larger.
const SHOWN_CELLS: u32 = 100_000;

/// The newest output of a screen, and the size of the terminal to replay it in.
pub struct Look {
    /// Newest first.
    newest: Vec<Arc<Vec<u8>>>,
    /// The offset of the oldest of it.
    from: u64,
    rows: u16,
    cols: u16,
}

/// Why a look shows no rows. It says nothing of what the screen shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GaveUp {
    /// The grid is larger than a look builds.
    TooLarge,
    /// The output was not replayed within the time given.
    TooSlow,
}

impl Screen {
    /// Takes the newest recorded output back into memory, as a screen that has run all along holds
    /// it, so that a look sees the screen after the engine starts again. A pane that records
    /// nothing keeps none. It reads the disk: call it before the engine serves.
    pub(crate) fn recall(&mut self) -> errors::Result<()> {
        let Some(disk) = self.log() else {
            return Ok(());
        };
        if !self.live.is_empty() {
            return Ok(());
        }
        let mut from = disk.align_forward(self.next.saturating_sub(SHOWN_BYTES as u64));
        let mut records = Vec::new();
        // One read returns a bounded batch.
        while from < self.next {
            let batch = disk
                .read(from, self.next, SHOWN_BYTES)
                .map_err(errors::storage)?;
            let Some(end) = batch.last().map(Record::end).filter(|end| *end > from) else {
                break;
            };
            from = end;
            records.extend(batch);
        }
        // What memory holds reaches the newest output, or it would not be its tail.
        if from != self.next {
            Line::new("engine.screen_recall_short").emit();
        } else {
            for record in records {
                self.keep_live(match record {
                    Record::Data { offset, bytes } => LiveRecord::Data {
                        offset,
                        bytes: Arc::new(bytes),
                    },
                    Record::Gap { from, to } => LiveRecord::Gap { from, to },
                });
            }
        }
        Ok(())
    }

    /// What a look at this screen reads: the newest output held in memory, up to the last gap.
    pub fn look(&self, rows: u16, cols: u16) -> Look {
        let mut bytes = 0;
        let mut from = self.next;
        let mut newest = Vec::new();
        for record in self.live.iter().rev() {
            let LiveRecord::Data {
                offset,
                bytes: data,
            } = record
            else {
                break;
            };
            from = *offset;
            newest.push(Arc::clone(data));
            bytes += data.len();
            if bytes >= SHOWN_BYTES {
                break;
            }
        }
        Look {
            newest,
            from,
            rows: rows.max(1),
            cols: cols.max(1),
        }
    }
}

impl Look {
    /// Where the output it replays starts.
    pub(crate) fn from(&self) -> u64 {
        self.from
    }

    /// The rows the terminal shows. What is older than the output held is left blank, never
    /// guessed, and part of an output is another screen: there are none unless all of it was
    /// replayed `within` the time. Call it off the Core lock.
    ///
    /// With the `prompt` of a program, its input line is out of the box it is drawn in, and one
    /// that holds only what the program writes where nothing was typed (a placeholder, a
    /// suggestion: faint text) reads as its mark.
    pub fn rows(
        &self,
        within: Duration,
        prompt: Option<&ShownPrompt>,
    ) -> Result<Vec<String>, GaveUp> {
        if u32::from(self.rows) * u32::from(self.cols) > SHOWN_CELLS {
            return Err(GaveUp::TooLarge);
        }
        let mut terminal = vt100::Parser::new(self.rows, self.cols, 0);
        let started = Instant::now();
        let mut slices = self
            .newest
            .iter()
            .rev()
            .flat_map(|data| data.chunks(SHOWN_SLICE))
            .peekable();
        while let Some(slice) = slices.next() {
            terminal.process(slice);
            if slices.peek().is_some() && started.elapsed() > within {
                return Err(GaveUp::TooSlow);
            }
        }
        let screen = terminal.screen();
        let mut rows: Vec<String> = screen.rows(0, self.cols).collect();
        let Some(prompt) = prompt else {
            return Ok(rows);
        };
        if let Some(boxed) = &prompt.boxed {
            let cursor = (!screen.hide_cursor()).then(|| screen.cursor_position());
            return Ok(boxed.opened(&rows, prompt.mark, cursor));
        }
        without_ghost(screen, prompt, &mut rows);
        Ok(rows)
    }
}

const BRIGHT_BLACK: u8 = 8;

/// Takes the faint text out of every row that starts with the mark and holds nothing else, and out
/// of the indented rows such a text goes on to. That is every such row of the screen, not only the
/// input line: a prompt is read from the last row with the mark, so no other row is taken for it.
fn without_ghost(screen: &vt100::Screen, prompt: &ShownPrompt, rows: &mut [String]) {
    let (mark, grey) = (prompt.mark, prompt.grey);
    let mut at = 0;
    while at < rows.len() {
        if !rows[at].starts_with(mark) || !faint(screen, at, 1, grey) {
            at += 1;
            continue;
        }
        rows[at] = mark.to_string();
        at += 1;
        while at < rows.len() && rows[at].starts_with("  ") && faint(screen, at, 0, grey) {
            rows[at].clear();
            at += 1;
        }
    }
}

/// Whether the row holds text from the column `from` on, all of it faint, or bright black when the
/// program draws it `grey`: the one other cell may
/// be the first, drawn in reverse, which is how a program that hides the terminal's cursor draws
/// its own over a placeholder. A draft of one letter under that cursor with faint text after it is
/// drawn the same way, and reads as empty too.
fn faint(screen: &vt100::Screen, row: usize, from: u16, grey: bool) -> bool {
    let ghost = |cell: &vt100::Cell| {
        cell.dim() || (grey && cell.fgcolor() == vt100::Color::Idx(BRIGHT_BLACK))
    };
    let row = u16::try_from(row).unwrap_or(u16::MAX);
    let mut text = (from..screen.size().1)
        .filter_map(|col| screen.cell(row, col))
        .filter(|cell| !cell.contents().trim().is_empty())
        .peekable();
    text.next_if(|cell| cell.inverse() && !cell.dim());
    text.peek().is_some() && text.all(ghost)
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn shown(output: &[u8], size: (u16, u16), within: Duration) -> Result<Vec<String>, GaveUp> {
        shown_to(output, size, within, None)
    }

    fn shown_to(
        output: &[u8],
        (rows, cols): (u16, u16),
        within: Duration,
        prompt: Option<&ShownPrompt>,
    ) -> Result<Vec<String>, GaveUp> {
        let directory = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let mut screen = Screen::open(&directory, false).unwrap();
        screen.append_data_flushed(0, output.to_vec()).unwrap();
        let rows = screen.look(rows, cols).rows(within, prompt);
        std::fs::remove_dir_all(directory).unwrap();
        rows
    }

    #[test]
    fn a_look_shows_the_screen_or_says_why_it_gave_up() {
        let drawn = b"\x1b[2J\x1b[Hfirst\r\nsecond";
        let second = Duration::from_secs(1);
        assert_eq!(
            shown(drawn, (3, 10), second).unwrap(),
            ["first", "second", ""]
        );
        // A replay of more than one slice, with no time for it.
        let mut long = b"\x1b[2J".repeat(SHOWN_SLICE);
        long.extend_from_slice(drawn);
        assert_eq!(shown(&long, (3, 10), Duration::ZERO), Err(GaveUp::TooSlow));
        assert_eq!(shown(drawn, (400, 300), second), Err(GaveUp::TooLarge));
    }

    /// What a harness draws in its empty input line, replayed from the screens of the real
    /// programs, and what a person types there.
    #[test]
    fn a_placeholder_or_a_suggestion_leaves_the_input_line_empty() {
        // Each path is written whole, so the gate's scan of what a crate reads finds it.
        macro_rules! recorded {
            ($slug:literal, $name:literal, $path:literal) => {
                ($slug, $name, include_bytes!($path).as_slice())
            };
        }
        let recorded = [
            recorded!(
                "claude",
                "empty-placeholder",
                "../../../soyeht-transcript/tests/fixtures/claude/prompts/empty-placeholder.ansi"
            ),
            recorded!(
                "claude",
                "empty-suggestion",
                "../../../soyeht-transcript/tests/fixtures/claude/prompts/empty-suggestion.ansi"
            ),
            recorded!(
                "claude",
                "empty-cleared",
                "../../../soyeht-transcript/tests/fixtures/claude/prompts/empty-cleared.ansi"
            ),
            recorded!(
                "claude",
                "typed",
                "../../../soyeht-transcript/tests/fixtures/claude/prompts/typed.ansi"
            ),
            recorded!(
                "claude",
                "long-paste",
                "../../../soyeht-transcript/tests/fixtures/claude/prompts/long-paste.ansi"
            ),
            recorded!(
                "codex",
                "empty-placeholder",
                "../../../soyeht-transcript/tests/fixtures/codex/prompts/empty-placeholder.ansi"
            ),
            recorded!(
                "codex",
                "empty-after-turn",
                "../../../soyeht-transcript/tests/fixtures/codex/prompts/empty-after-turn.ansi"
            ),
            recorded!(
                "codex",
                "empty-cleared",
                "../../../soyeht-transcript/tests/fixtures/codex/prompts/empty-cleared.ansi"
            ),
            recorded!(
                "codex",
                "typed",
                "../../../soyeht-transcript/tests/fixtures/codex/prompts/typed.ansi"
            ),
            recorded!(
                "codex",
                "long-paste",
                "../../../soyeht-transcript/tests/fixtures/codex/prompts/long-paste.ansi"
            ),
            recorded!(
                "agy",
                "start",
                "../../../soyeht-transcript/tests/fixtures/agy/prompts/start.ansi"
            ),
            recorded!(
                "agy",
                "start-36-columns",
                "../../../soyeht-transcript/tests/fixtures/agy/prompts/start-36-columns.ansi"
            ),
            recorded!(
                "agy",
                "after-turn",
                "../../../soyeht-transcript/tests/fixtures/agy/prompts/after-turn.ansi"
            ),
            recorded!(
                "agy",
                "typed",
                "../../../soyeht-transcript/tests/fixtures/agy/prompts/draft.ansi"
            ),
        ];
        let second = Duration::from_secs(1);
        for (slug, name, output) in recorded {
            let harness = soyeht_transcript::HARNESSES
                .iter()
                .find(|harness| harness.slug == slug)
                .unwrap();
            let prompt = harness.prompt.shown.unwrap();
            let narrow = name.ends_with("36-columns");
            let size = if narrow { (24, 36) } else { (40, 120) };
            let rows = shown_to(output, size, second, Some(prompt)).unwrap();
            assert!(prompt.takes(&rows), "{slug} {name}");
            // A long paste is drawn as a short mark that stands for it, which is text too.
            let held = matches!(name, "typed" | "long-paste");
            assert_eq!(prompt.bare(&rows), !held, "{slug} {name}");
        }
        // Text a person typed stays, also with the cursor drawn on its first character, and a
        // lone character under the cursor is a draft. A wrapped suggestion is not.
        let claude = soyeht_transcript::HARNESSES
            .iter()
            .find(|harness| harness.slug == "claude")
            .unwrap();
        let prompt = claude.prompt.shown.unwrap();
        let line = |drawn: &str| {
            let rule = "─".repeat(20);
            let output = format!("{rule}\r\n{drawn}\r\n{rule}");
            let second = Duration::from_secs(1);
            let rows = shown_to(output.as_bytes(), (6, 40), second, Some(prompt)).unwrap();
            prompt.bare(&rows)
        };
        assert!(!line("❯ \u{1b}[7ma\u{1b}[0m draft"));
        assert!(!line("❯ \u{1b}[7ma\u{1b}[0m"));
        assert!(!line("❯ typed \u{1b}[2mthen faint\u{1b}[0m"));
        assert!(line("❯ \u{1b}[2ma suggestion that\r\n  goes on\u{1b}[0m"));
        // One cell in reverse and not faint, the program's cursor, before faint text.
        assert!(line("❯ \u{1b}[7mr\u{1b}[0;2mun the tests\u{1b}[0m"));
        assert!(!line("❯ \u{1b}[2mfaint\u{1b}[0m\r\n  typed"));
    }

    /// The box stays on the screen under a menu, which has the cursor, and a question hides it.
    #[test]
    fn a_line_in_a_box_is_read_only_with_the_cursor_in_it() {
        let prompt = soyeht_transcript::prompt("registry.opencode").unwrap();
        let prompt = prompt.shown.unwrap();
        let rests = |after: &str| {
            let drawn = format!(
                "\u{1b}[2J\u{1b}[H┃\r\n┃\r\n┃\r\n┃  Build · a-model\r\n╹{}{after}",
                "▀".repeat(30)
            );
            let second = Duration::from_secs(1);
            let rows = shown_to(drawn.as_bytes(), (8, 40), second, Some(prompt)).unwrap();
            prompt.bare(&rows) && prompt.takes(&rows)
        };
        assert!(rests("\u{1b}[2;4H"));
        assert!(!rests("\u{1b}[7;4H"));
        assert!(!rests("\u{1b}[2;4H\u{1b}[?25l"));
    }

    #[test]
    fn a_recorded_screen_is_taken_back_after_a_restart() {
        let second = Duration::from_secs(1);
        let rows = |screen: &Screen| screen.look(6, 40).rows(second, None).unwrap();
        let directory = std::env::temp_dir().join(Uuid::new_v4().to_string());
        // More than one read of the disk returns, and more than a look takes.
        let mut output = Vec::new();
        for line in 0..40_000 {
            output.extend_from_slice(format!("line {line}\r\n").as_bytes());
        }
        output.extend_from_slice(b"last");
        let mut screen = Screen::open(&directory, true).unwrap();
        screen.append_data_flushed(0, output.clone()).unwrap();
        let shown = rows(&screen);
        drop(screen);
        let mut screen = Screen::open(&directory, true).unwrap();
        assert!(rows(&screen).iter().all(String::is_empty));
        screen.recall().unwrap();
        assert_eq!(rows(&screen), shown);
        assert!(shown.contains(&"last".to_owned()), "{shown:?}");
        // What follows a gap is all a look sees.
        let next = screen.next_offset();
        screen
            .append_flushed(Record::Gap {
                from: next,
                to: next + 10,
            })
            .unwrap();
        screen
            .append_data_flushed(next + 10, b"after".to_vec())
            .unwrap();
        drop(screen);
        let mut screen = Screen::open(&directory, true).unwrap();
        screen.recall().unwrap();
        assert_eq!(rows(&screen)[0], "after");
        std::fs::remove_dir_all(directory).unwrap();

        // A pane that records nothing keeps nothing.
        let directory = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let mut screen = Screen::open(&directory, false).unwrap();
        screen.append_data_flushed(0, b"gone".to_vec()).unwrap();
        drop(screen);
        let mut screen = Screen::open(&directory, false).unwrap();
        screen.recall().unwrap();
        assert!(rows(&screen).iter().all(String::is_empty));
        std::fs::remove_dir_all(directory).unwrap();
    }
}
