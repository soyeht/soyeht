//! A replay is drawn at the sizes it was written at (ADR 0224). A program writes for the size its
//! terminal has, so each stretch of the history is laid out at its own and the result is fitted to
//! the view. From the first stretch of another size on, a replay waits until all of it is here, and is
//! drawn in one step when a view shows the pane: no frame shows a size the view does not have, and
//! a pane nobody looks at costs nothing.

use super::{Alternate, TerminalScreen};

use soyeht_protocol::limits::{TAIL_BYTES, TERMINAL_SIZES};

/// What a pane nobody looks at may keep waiting: a whole tail and a quarter. Past it the output is
/// drawn in the pane's turn (`State::draw_one_overdue_history`), and none is dropped: what a program
/// says once, as that it draws the whole screen, would be lost with it.
const MOST_WAITING_BYTES: usize = TAIL_BYTES + TAIL_BYTES / 4;

/// Output written at one size (rows, columns).
struct Stretch {
    size: (u16, u16),
    bytes: Vec<u8>,
}

/// A replay that is not drawn yet, and what the program wrote after it.
#[derive(Default)]
pub(super) struct Held {
    stretches: Vec<Stretch>,
    bytes: usize,
    /// All of the replay is here.
    whole: bool,
}

impl Held {
    /// Output of `size` follows. A size nothing was written at is dropped, and past the sizes a
    /// replay may have the oldest output takes the size of the output after it, as in the engine:
    /// each size costs a layout of all that is drawn so far.
    fn begin(&mut self, size: (u16, u16)) {
        self.stretches.pop_if(|last| last.bytes.is_empty());
        self.stretches.push(Stretch {
            size,
            bytes: Vec::new(),
        });
        if self.stretches.len() > TERMINAL_SIZES {
            let mut oldest = self.stretches.remove(0).bytes;
            let next = &mut self.stretches[0].bytes;
            oldest.append(next);
            *next = oldest;
        }
    }
}

impl TerminalScreen {
    /// What a replay brings next was written for a terminal of `size` (rows, columns). `None`: the
    /// replay is over. What the program writes after it is of the last size said, until `resized_to`
    /// says another.
    pub fn written_at(&mut self, size: Option<(u16, u16)>) {
        if let Some((rows, cols)) = size {
            let size = Self::fitted(rows, cols);
            if self.is_holding() || size != self.size() {
                self.held.begin(size);
            }
        }
        self.held.whole = size.is_none();
    }

    /// The program's terminal has `size` (rows, columns) from here on. Output that is drawn as it
    /// comes is drawn at the size of the screen, so it matters only to output that waits.
    pub fn resized_to(&mut self, (rows, cols): (u16, u16)) {
        if self.is_holding() {
            self.held.begin(Self::fitted(rows, cols));
        }
    }

    fn is_holding(&self) -> bool {
        !self.held.stretches.is_empty()
    }

    /// Keeps `bytes` when they belong to a replay that waits, or come after it. False when they do
    /// not.
    pub(super) fn hold(&mut self, bytes: &[u8]) -> bool {
        let Some(stretch) = self.held.stretches.last_mut() else {
            return false;
        };
        stretch.bytes.extend_from_slice(bytes);
        self.held.bytes += bytes.len();
        true
    }

    /// Whether more waits than may.
    pub(crate) fn is_overdue(&self) -> bool {
        self.held.bytes > MOST_WAITING_BYTES
    }

    /// Draws the replay that waits, if all of it is here. A view asks for it before it shows the
    /// screen (`State::shown_screen`).
    pub(crate) fn draw_whole_replay(&mut self) {
        if self.held.whole && self.is_holding() {
            self.draw_held();
        }
    }

    /// Draws what waits on a pane nobody looks at. What comes after it, of the replay or of the
    /// program, waits again at its size.
    pub(crate) fn draw_overdue(&mut self) {
        let whole = self.held.whole;
        let last = self.draw_held();
        if last != self.size() {
            self.held.begin(last);
        }
        self.held.whole = whole;
    }

    /// Draws what waits, and returns the size of what comes after it. A pane that is shown is fed
    /// that at the size of its view: kept, each frame would lay the screen out twice.
    fn draw_held(&mut self) -> (u16, u16) {
        let own = self.size();
        let mut last = own;
        for Stretch { size, bytes } in std::mem::take(&mut self.held).stretches {
            last = size;
            if !bytes.is_empty() {
                self.resize_with(size.0, size.1, Alternate::Kept);
                self.feed_now(&bytes);
            }
        }
        self.resize_with(own.0, own.1, Alternate::Kept);
        last
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::streams::StreamOutput;
    use crate::testing::{cases, connected, rows, texts};
    use crate::{Event, State};
    use serde_json::Value;

    fn cells(value: &Value) -> Option<u16> {
        value.as_u64().map(|cells| u16::try_from(cells).unwrap())
    }

    /// Feeds the stretches of `case` as a replay brings them, `chunk` bytes at a time.
    fn replay(screen: &mut TerminalScreen, case: &Value, chunk: usize) {
        screen.reset();
        for stretch in case["stretches"].as_array().unwrap() {
            // A stretch with no size is from before the engine kept them.
            if let Some(cols) = cells(&stretch["cols"]) {
                let rows = cells(&stretch["rows"]).unwrap_or(screen.size().0);
                screen.written_at(Some((rows, cols)));
            }
            // The bytes of a stretch that ends inside a character.
            let output = match stretch["bytes"].as_array() {
                Some(bytes) => bytes
                    .iter()
                    .map(|byte| byte.as_u64().unwrap() as u8)
                    .collect(),
                None => stretch["output"].as_str().unwrap().as_bytes().to_vec(),
            };
            for bytes in output.chunks(chunk) {
                screen.feed(bytes);
            }
        }
        screen.written_at(None);
        screen.draw_whole_replay();
    }

    fn check(chunk: usize, times: usize) {
        for case in cases("terminal-history", "replay") {
            let size = |name: &str| cells(&case[name]).unwrap();
            let mut screen = TerminalScreen::new(size("rows"), size("cols"));
            for _ in 0..times {
                replay(&mut screen, &case, chunk);
            }
            assert_eq!(screen.size(), (size("rows"), size("cols")));
            let expected = texts(&case["screen"]);
            assert_eq!(
                rows(&screen)[..expected.len()],
                expected[..],
                "{}",
                case["name"]
            );
            let above = texts(&case["history"]);
            screen.scroll(i32::from(u16::MAX));
            assert_eq!(rows(&screen)[..above.len()], above[..], "{}", case["name"]);
        }
    }

    #[test]
    fn a_replay_is_drawn_at_the_sizes_it_was_written_at() {
        check(usize::MAX, 1);
    }

    #[test]
    fn a_replay_cut_in_the_middle_of_its_sequences_is_drawn_the_same() {
        check(3, 1);
    }

    #[test]
    fn a_replay_that_comes_twice_is_drawn_once() {
        check(usize::MAX, 2);
    }

    #[test]
    fn nothing_of_another_size_is_shown_before_it_is_whole() {
        let mut screen = TerminalScreen::new(4, 10);
        screen.written_at(Some((4, 20)));
        screen.feed(b"twelve wide!");
        assert_eq!(screen.size(), (4, 10));
        screen.written_at(Some((4, 10)));
        screen.feed(b"\r\nnow");
        // A view that is drawn now shows what it had, and so does one that is not told to draw.
        screen.draw_whole_replay();
        assert!(screen.contents().trim().is_empty());
        screen.written_at(None);
        assert!(screen.contents().trim().is_empty());
        screen.draw_whole_replay();
        assert_eq!(screen.size(), (4, 10));
        assert!(screen.contents().starts_with("twelve wid"));
        assert!(screen.contents().contains("now"));
    }

    #[test]
    fn sizes_without_end_cost_a_layout_for_the_most_a_replay_may_have() {
        let mut screen = TerminalScreen::new(4, 10);
        for (index, cols) in (20..120).enumerate() {
            screen.written_at(Some((4, cols)));
            if index % 2 == 0 {
                screen.feed(b"line\r\n");
            }
        }
        assert_eq!(screen.held.stretches.len(), TERMINAL_SIZES);
        assert_eq!(screen.held.bytes, 50 * b"line\r\n".len());
        screen.written_at(None);
        assert!(screen.held.stretches.len() <= TERMINAL_SIZES + 1);
    }

    /// The panes of tabs that are not shown, after a connection: their programs write, and none of
    /// their histories is laid out. A tab that is shown lays out its own.
    #[test]
    fn many_hidden_panes_that_write_draw_nothing_until_one_is_shown() {
        let mut screens: Vec<_> = (0..30).map(|_| TerminalScreen::new(4, 10)).collect();
        for screen in &mut screens {
            screen.written_at(Some((4, 20)));
            screen.feed(b"old\r\n");
            screen.written_at(None);
            screen.feed(b"new");
        }
        let blank = |screen: &TerminalScreen| screen.contents().trim().is_empty();
        assert!(screens.iter().all(blank));
        screens[7].draw_whole_replay();
        let shown = screens[7].contents();
        assert_eq!(shown.lines().take(2).collect::<Vec<_>>(), ["old", "new"]);
        assert_eq!(screens.iter().filter(|screen| !blank(screen)).count(), 1);
    }

    #[test]
    fn a_size_that_changes_while_output_waits_is_that_of_the_output_after_it() {
        let mut screen = TerminalScreen::new(4, 10);
        screen.resized_to((4, 30));
        screen.feed(b"twelve wide!\r\n");
        assert_eq!(rows(&screen)[..2], ["twelve wid", "e!"]);

        screen.reset();
        screen.written_at(Some((4, 20)));
        screen.feed(b"old\r\n");
        screen.written_at(None);
        // The end of the row is column 20, then 12, where the last cell of the text gives way.
        screen.feed(b"a\x1b[99Gb\r\n");
        screen.resized_to((4, 12));
        screen.feed(b"twelve wide!\x1b[99G.");
        let sizes: Vec<_> = screen.held.stretches.iter().map(|one| one.size).collect();
        assert_eq!(sizes, [(4, 20), (4, 12)]);
        screen.resize(4, 40);
        screen.draw_whole_replay();
        let shown = rows(&screen);
        assert_eq!((shown[1].len(), shown[2].as_str()), (20, "twelve wide."));
    }

    #[test]
    fn a_program_that_draws_the_whole_screen_keeps_it_when_its_size_is_not_the_views() {
        for (rows, cols, second) in [(6, 40, "a second row"), (4, 8, "a second")] {
            let mut screen = TerminalScreen::new(rows, cols);
            screen.written_at(Some((5, 20)));
            screen.feed(b"$ edit\r\n\x1b[?1049h\x1b[H\x1b[1mfirst\x1b[m\r\na second row\x1b[1;3H");
            screen.written_at(None);
            screen.draw_whole_replay();
            assert_eq!(screen.size(), (rows, cols));
            assert!(screen.alternate_screen());
            let shown = screen.contents();
            assert_eq!(shown.lines().collect::<Vec<_>>(), ["first", second]);
            assert!(screen.row_runs(0)[0].bold);
            assert_eq!(screen.parser.screen().cursor_position(), (0, 2));
        }
    }

    /// The view is narrower, and its last column is the first of a wide character's two.
    #[test]
    fn a_whole_screen_cut_by_a_narrower_view_keeps_its_colours_and_no_half_of_a_character() {
        let mut screen = TerminalScreen::new(3, 4);
        screen.written_at(Some((3, 20)));
        screen.feed("\x1b[?1049h\x1b[H\x1b[31mabc\u{6f22}\x1b[32md\x1b[m\r\nxy\r\n".as_bytes());
        screen.feed("\x1b[32m\u{6f22}\u{5b57}\u{6f22}\x1b[H".as_bytes());
        screen.written_at(None);
        screen.draw_whole_replay();
        assert_eq!(rows(&screen), ["abc", "xy", "\u{6f22}\u{5b57}"]);
        let colour = |row| screen.row_runs(row)[0].fg;
        assert_eq!(colour(0), super::super::CellColor::Indexed(1));
        assert_eq!(colour(2), super::super::CellColor::Indexed(2));
    }

    #[test]
    fn a_replay_past_what_may_wait_is_drawn_and_its_rest_waits_at_its_size() {
        let mut screen = TerminalScreen::new(4, 10);
        screen.written_at(Some((4, 20)));
        let line = b"line\r\n".repeat(1000);
        while !screen.is_overdue() {
            screen.feed(&line);
        }
        screen.draw_overdue();
        assert!(!screen.is_overdue());
        assert_eq!(screen.size(), (4, 10));
        screen.feed(b"twelve wide!");
        screen.written_at(None);
        assert!(!screen.contents().contains("twelve"));
        screen.draw_whole_replay();
        assert!(screen.contents().contains("twelve wid"));
    }

    /// A pane this client does not size: its program goes on writing for the terminal it has.
    #[test]
    fn what_a_program_writes_unseen_after_an_overdue_draw_is_of_its_size_until_the_pane_is_shown() {
        let mut screen = TerminalScreen::new(4, 10);
        screen.written_at(Some((4, 15)));
        screen.feed(b"old\r\n");
        screen.written_at(None);
        let line = b"line\r\n".repeat(1000);
        while !screen.is_overdue() {
            screen.feed(&line);
        }
        screen.draw_overdue();
        assert_eq!(rows(&screen)[..2], ["line", "line"]);
        // The last column is the 15th while nobody looks, and then the view's.
        screen.feed(b"ab\x1b[99G.\r\n");
        assert_eq!(rows(&screen)[2], "line", "it waits");
        screen.draw_whole_replay();
        assert_eq!(rows(&screen), ["line", "ab", "    .", ""]);
        screen.feed(b"\x1b[99G.");
        assert_eq!(rows(&screen)[3], "         .", "it is fed as it comes");
    }

    #[test]
    fn a_replay_that_starts_over_forgets_what_waited() {
        let mut screen = TerminalScreen::new(4, 10);
        screen.written_at(Some((4, 20)));
        screen.feed(b"old");
        screen.reset();
        screen.feed(b"new");
        assert!(screen.contents().starts_with("new"));
    }

    /// Programs that draw the whole screen, left running in two panes nobody looks at after a
    /// connection: past what may wait each is drawn in its turn, and nothing they said once is lost.
    #[test]
    fn a_full_screen_program_that_writes_unseen_is_still_on_its_screen_when_it_is_shown() {
        let panes = ["t1", "t2"];
        let mut state = connected(&panes.map(|id| (id, "terminal")));
        let written = |pane_id: &str, size| StreamOutput::WrittenAt {
            pane_id: pane_id.into(),
            size,
        };
        let bytes = |pane_id: &str, bytes: &[u8]| StreamOutput::Bytes {
            pane_id: pane_id.into(),
            bytes: bytes.to_vec(),
        };
        let frame = "\x1b[Hload 0.5\x1b[K\r\n\x1b[J".repeat(1000);
        let mut sent = 0;
        for pane_id in panes {
            for output in [
                written(pane_id, Some((24, 120))),
                bytes(pane_id, b"$ top\r\n\x1b[?1049h\x1b[?2004h\x1b[?1h"),
                written(pane_id, None),
            ] {
                state.apply(Event::Terminal(output));
            }
        }
        while sent <= soyeht_protocol::limits::TAIL_BYTES * 3 / 2 {
            for pane_id in panes {
                state.apply(Event::Terminal(bytes(pane_id, frame.as_bytes())));
            }
            sent += frame.len();
        }
        let drawn = |state: &State| {
            let on_screen = |id: &&str| state.screen(id).unwrap().contents().contains("load");
            panes.iter().filter(|id| on_screen(id)).count()
        };
        assert_eq!(drawn(&state), 0);
        state.draw_one_overdue_history();
        assert_eq!(drawn(&state), 1);
        state.draw_one_overdue_history();
        assert_eq!(drawn(&state), 2);
        for pane_id in panes {
            state.apply(Event::Terminal(bytes(pane_id, b"\x1b[Hload 0.7")));
            let screen = state.shown_screen(pane_id).unwrap();
            assert_eq!(screen.contents().trim_end(), "load 0.7");
            assert!(screen.bracketed_paste());
            // The program ends: what was there before it comes back.
            state.apply(Event::Terminal(bytes(pane_id, b"\x1b[?1049l$ ")));
            let screen = state.screen(pane_id).unwrap();
            assert_eq!(screen.contents().trim_end(), "$ top\n$");
        }
    }
}
