//! A replay is drawn at the sizes it was written at (ADR 0224). A program writes for the size its
//! terminal has, so each stretch of the history is laid out at its own and the result is fitted to
//! the view. From the first stretch of another size on, a replay waits until all of it is here, and is
//! drawn in one step when a view shows the pane: no frame shows a size the view does not have, and
//! a pane nobody looks at costs nothing.

use super::TerminalScreen;

use soyeht_protocol::limits::{TAIL_BYTES, TERMINAL_SIZES};

/// How far what waits may pass a whole tail before its oldest output is dropped.
const SLACK_BYTES: usize = TAIL_BYTES / 4;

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
    /// Output of `size` follows. A size nothing was written at is dropped.
    fn begin(&mut self, size: (u16, u16)) {
        self.stretches.pop_if(|last| last.bytes.is_empty());
        self.stretches.push(Stretch {
            size,
            bytes: Vec::new(),
        });
    }

    /// Past the sizes a replay may have, takes the oldest output to have the size of the output after
    /// it, as the engine does: each size costs a layout of all that is drawn so far.
    fn merge_oldest(&mut self) {
        if self.stretches.len() > TERMINAL_SIZES {
            let mut oldest = self.stretches.remove(0).bytes;
            let next = &mut self.stretches[0].bytes;
            oldest.append(next);
            *next = oldest;
        }
    }

    /// Drops the oldest output past a whole tail, up to the end of a line: a replay asked for now
    /// would not have it either.
    fn drop_oldest(&mut self) {
        let mut extra = self.bytes.saturating_sub(TAIL_BYTES);
        while let Some(oldest) = self.stretches.first_mut() {
            if oldest.bytes.len() <= extra {
                extra -= oldest.bytes.len();
                self.stretches.remove(0);
                continue;
            }
            let line_end = oldest.bytes[extra..].iter().position(|byte| *byte == b'\n');
            oldest
                .bytes
                .drain(..line_end.map_or(extra, |at| extra + at + 1));
            break;
        }
        self.bytes = self.stretches.iter().map(|kept| kept.bytes.len()).sum();
    }
}

impl TerminalScreen {
    /// What is fed next was written for a terminal of `size` (rows, columns), or, with `None`, for the
    /// size this screen has: the replay is over.
    pub fn written_at(&mut self, size: Option<(u16, u16)>) {
        let own = self.size();
        let size_or_own = size.map_or(own, |(rows, cols)| Self::fitted(rows, cols));
        if !self.held.stretches.is_empty() || size_or_own != own {
            self.held.begin(size_or_own);
            if size.is_some() {
                self.held.merge_oldest();
            }
            self.held.whole = size.is_none();
        }
    }

    /// Keeps `bytes` when they belong to a replay that waits, or come after it. False when they do
    /// not.
    pub(super) fn hold(&mut self, bytes: &[u8]) -> bool {
        let Some(stretch) = self.held.stretches.last_mut() else {
            return false;
        };
        stretch.bytes.extend_from_slice(bytes);
        self.held.bytes += bytes.len();
        if self.held.bytes > TAIL_BYTES + SLACK_BYTES {
            self.held.drop_oldest();
        }
        true
    }

    /// Draws the replay that waits, if all of it is here. A view asks for it before it shows the
    /// screen (`State::shown_screen`).
    pub(crate) fn draw_whole_replay(&mut self) {
        if !self.held.whole {
            return;
        }
        let held = std::mem::take(&mut self.held);
        let (rows, cols) = self.size();
        for Stretch { size, bytes } in held.stretches {
            self.resize(size.0, size.1);
            self.feed_now(&bytes);
        }
        self.resize(rows, cols);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::cases;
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
            let expected: Vec<&str> = case["screen"]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| row.as_str().unwrap())
                .collect();
            let contents = screen.contents();
            let shown: Vec<&str> = contents.lines().map(str::trim_end).collect();
            let shown: Vec<&str> = (0..expected.len())
                .map(|row| shown.get(row).copied().unwrap_or_default())
                .collect();
            assert_eq!(shown, expected, "{}", case["name"]);
            let above: Vec<&str> = case["history"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|row| row.as_str().unwrap())
                .collect();
            screen.scroll(i32::from(u16::MAX));
            let contents = screen.contents();
            let kept: Vec<&str> = contents.lines().map(str::trim_end).collect();
            assert_eq!(kept[..above.len()], above[..], "{}", case["name"]);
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
    fn a_hidden_pane_that_writes_without_end_keeps_its_newest_tail() {
        let mut screen = TerminalScreen::new(4, 10);
        screen.written_at(Some((4, 20)));
        screen.feed(b"old\r\n");
        screen.written_at(None);
        let line = "line\r\n".repeat(1000);
        for _ in 0..2 * TAIL_BYTES / line.len() {
            screen.feed(line.as_bytes());
            assert!(screen.held.bytes <= TAIL_BYTES + SLACK_BYTES);
        }
        assert!(screen.held.bytes >= TAIL_BYTES - line.len());
        assert!(screen.held.stretches[0].bytes.starts_with(b"line"));
        screen.feed(b"end");
        screen.draw_whole_replay();
        assert!(screen.contents().ends_with("end"));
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
}
