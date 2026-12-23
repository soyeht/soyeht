//! What a terminal of the pane's size shows after its newest output: copied under the Core lock at
//! the cost of a few shared pointers ([`Screen::look`]), and replayed off it ([`Look::rows`]).

use super::{LiveRecord, Screen};
use crate::errors;
use soyeht_store::segments::Record;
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
        let Some(disk) = &self.disk else {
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
        if from == self.next {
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
        let mut newest = Vec::new();
        for record in self.live.iter().rev() {
            let LiveRecord::Data { bytes: data, .. } = record else {
                break;
            };
            newest.push(Arc::clone(data));
            bytes += data.len();
            if bytes >= SHOWN_BYTES {
                break;
            }
        }
        Look {
            newest,
            rows: rows.max(1),
            cols: cols.max(1),
        }
    }
}

impl Look {
    /// The rows the terminal shows. What is older than the output held is left blank, never
    /// guessed, and part of an output is another screen: there are none unless all of it was
    /// replayed `within` the time. Call it off the Core lock.
    pub fn rows(&self, within: Duration) -> Result<Vec<String>, GaveUp> {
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
        Ok(terminal.screen().rows(0, self.cols).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn shown(
        output: &[u8],
        (rows, cols): (u16, u16),
        within: Duration,
    ) -> Result<Vec<String>, GaveUp> {
        let directory = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let mut screen = Screen::open(&directory, false).unwrap();
        screen.append_data(0, output.to_vec()).unwrap();
        let rows = screen.look(rows, cols).rows(within);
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
}
