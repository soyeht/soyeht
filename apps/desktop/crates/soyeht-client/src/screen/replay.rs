//! A replay is drawn at the sizes it was written at (ADR 0224). A program writes for the size its
//! terminal has, so each stretch of the history is laid out at its own and the result is fitted to
//! the view. From the first stretch of another size on, a replay waits until all of it is here, and is
//! drawn in one step when a view shows the pane: no frame shows a size the view does not have, and
//! a pane nobody looks at costs nothing.

use super::TerminalScreen;

/// Output written at one size (rows, columns).
struct Stretch {
    size: (u16, u16),
    bytes: Vec<u8>,
}

/// What of a replay is not drawn yet.
#[derive(Default)]
pub(super) struct Held {
    stretches: Vec<Stretch>,
    /// All of the replay is here.
    whole: bool,
}

impl TerminalScreen {
    /// What is fed next was written for a terminal of `size` (rows, columns), or, with `None`, for the
    /// size this screen has: the replay is over.
    pub fn written_at(&mut self, size: Option<(u16, u16)>) {
        let Some((rows, cols)) = size else {
            self.held.whole = !self.held.stretches.is_empty();
            return;
        };
        let size = Self::fitted(rows, cols);
        if !self.held.stretches.is_empty() || size != self.size() {
            self.held.whole = false;
            self.held.stretches.push(Stretch {
                size,
                bytes: Vec::new(),
            });
        }
    }

    /// Keeps `bytes` when they belong to a replay that waits. False when they do not. What the
    /// program writes after it is fed, for its bell to ring when it rings, and the replay before it.
    pub(super) fn hold(&mut self, bytes: &[u8]) -> bool {
        self.draw_whole_replay();
        let Some(stretch) = self.held.stretches.last_mut() else {
            return false;
        };
        stretch.bytes.extend_from_slice(bytes);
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
            let output = stretch["output"].as_str().unwrap();
            for bytes in output.as_bytes().chunks(chunk) {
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
    fn a_program_that_writes_again_is_drawn_after_its_history() {
        let mut screen = TerminalScreen::new(4, 10);
        screen.written_at(Some((4, 20)));
        screen.feed(b"old\r\n");
        screen.written_at(None);
        screen.feed(b"new");
        let contents = screen.contents();
        assert_eq!(contents.lines().take(2).collect::<Vec<_>>(), ["old", "new"]);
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
