//! Terminal stream positions. Binary frames name a subscription by a connection-local
//! reference, replay events name it by stream id; both indexes lead back to the pane that owns
//! the position, so interleaved output can never reach another pane.

use crate::{Error, Result};
use soyeht_protocol::{
    StreamGapEvent, StreamInfo, StreamReplayDoneEvent, StreamReplayStartEvent, StreamResizedEvent,
    StreamSize,
    limits::{PANE_MAX_CELLS, TERMINAL_SIZES},
};
use std::collections::{HashMap, VecDeque};

/// What a stream produced for the pane that owns it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamOutput {
    /// A replay that starts from scratch: the screen must be cleared first.
    Reset {
        pane_id: String,
    },
    Bytes {
        pane_id: String,
        bytes: Vec<u8>,
    },
    /// Output the engine no longer retains was skipped.
    Gap {
        pane_id: String,
    },
    /// The bytes of a replay that follow were written for a terminal of `size` (rows, columns).
    /// `None`: the replay is over, and the bytes are of the size the pane has now (ADR 0224).
    WrittenAt {
        pane_id: String,
        size: Option<(u16, u16)>,
    },
    /// The live bytes that follow are written for a terminal of `size` (rows, columns). It matters
    /// where they wait behind a replay; elsewhere they are drawn at the size the pane has.
    Resized {
        pane_id: String,
        size: (u16, u16),
    },
}

impl StreamOutput {
    /// The pane the output belongs to.
    pub fn pane_id(&self) -> &str {
        match self {
            Self::Reset { pane_id }
            | Self::Bytes { pane_id, .. }
            | Self::Gap { pane_id }
            | Self::WrittenAt { pane_id, .. }
            | Self::Resized { pane_id, .. } => pane_id,
        }
    }
}

/// The most sizes that wait for their bytes: those of a replay, and one that changes meanwhile.
const MOST_WAITING: usize = TERMINAL_SIZES + 1;

#[derive(Debug, Clone)]
struct Position {
    stream_id: String,
    reference: u32,
    generation: u32,
    next: Option<u64>,
    /// The sizes the bytes have not reached yet, by where each one begins.
    sizes: VecDeque<(u64, (u16, u16))>,
    /// A replay is on its way: its end was not said yet.
    replaying: bool,
}

impl Position {
    fn start(&mut self, event: &StreamReplayStartEvent) -> Result<bool> {
        let from = decimal(&event.from_offset)?;
        let to = decimal(&event.to_offset)?;
        if event.stream_id != self.stream_id
            || event.generation != self.generation
            || from > to
            || !(event.reset || self.next == Some(from))
        {
            return Err(Error::Invalid("replay start does not continue the stream"));
        }
        self.next = Some(from);
        self.sizes.clear();
        for size in event.sizes.iter().flatten() {
            self.expect_size(size)?;
        }
        self.replaying = true;
        Ok(event.reset)
    }

    /// Output of `size` begins where it says. Past the most that wait, the oldest output takes the
    /// size of the output after it, as in the engine.
    fn expect_size(&mut self, size: &StreamSize) -> Result<()> {
        let (from, size) = size_of(size)?;
        match self.sizes.back_mut() {
            // Nothing was written at the one before.
            Some(last) if last.0 >= from => last.1 = size,
            _ => self.sizes.push_back((from, size)),
        }
        if self.sizes.len() > MOST_WAITING
            && let Some((oldest, _)) = self.sizes.pop_front()
            && let Some(next) = self.sizes.front_mut()
        {
            next.0 = oldest;
        }
        Ok(())
    }

    /// `bytes`, which end at the position now, cut where the size they were written at changes.
    fn stretches(&mut self, pane_id: &str, mut bytes: Vec<u8>) -> Vec<StreamOutput> {
        let mut outputs = Vec::new();
        let end = self.next.unwrap_or_default();
        while let Some((from, size)) = self.sizes.pop_front_if(|(from, _)| *from < end) {
            let rest = usize::try_from(end - from).unwrap_or(usize::MAX);
            let later = bytes.split_off(bytes.len().saturating_sub(rest));
            if !bytes.is_empty() {
                outputs.push(StreamOutput::Bytes {
                    pane_id: pane_id.to_owned(),
                    bytes,
                });
            }
            let pane_id = pane_id.to_owned();
            outputs.push(if self.replaying {
                let size = Some(size);
                StreamOutput::WrittenAt { pane_id, size }
            } else {
                StreamOutput::Resized { pane_id, size }
            });
            bytes = later;
        }
        outputs.push(StreamOutput::Bytes {
            pane_id: pane_id.to_owned(),
            bytes,
        });
        outputs
    }

    fn accept(&mut self, generation: u32, offset: u64, length: usize) -> Result<()> {
        let out_of_order = || Error::Invalid("terminal frame is out of order");
        if generation != self.generation || self.next != Some(offset) {
            return Err(out_of_order());
        }
        let end = u64::try_from(length)
            .map_err(|_| out_of_order())
            .and_then(|length| offset.checked_add(length).ok_or_else(out_of_order))?;
        self.next = Some(end);
        Ok(())
    }

    fn gap(&mut self, event: &StreamGapEvent) -> Result<bool> {
        let from = decimal(&event.from_offset)?;
        let to = decimal(&event.to_offset)?;
        if event.stream_id != self.stream_id || self.next != Some(from) || to < from {
            return Err(Error::Invalid("gap does not continue the stream"));
        }
        self.next = Some(to);
        Ok(to > from)
    }
}

/// The offset and the (rows, columns) of a size of the wire, within what a pane is sized to: the
/// screen that draws it has as many cells.
fn size_of(size: &StreamSize) -> Result<(u64, (u16, u16))> {
    let cells = |cells: u32| {
        let most = u16::try_from(PANE_MAX_CELLS).unwrap_or(u16::MAX);
        u16::try_from(cells).unwrap_or(most).clamp(1, most)
    };
    Ok((
        decimal(&size.from_offset)?,
        (cells(size.rows), cells(size.cols)),
    ))
}

fn decimal(text: &str) -> Result<u64> {
    text.parse()
        .map_err(|_| Error::Invalid("offset is not a decimal"))
}

/// Keeps every terminal stream of one connection independent.
#[derive(Debug, Default)]
pub struct TerminalStreams {
    positions: HashMap<String, Position>,
    pane_by_reference: HashMap<u32, String>,
    pane_by_stream: HashMap<String, String>,
}

impl TerminalStreams {
    /// Records the answer to `pane.stream.subscribe`.
    pub fn install(&mut self, info: &StreamInfo) -> Result<()> {
        let pane_id = &info.pane_id;
        let reference_free = self
            .pane_by_reference
            .get(&info.binary_pane_ref)
            .is_none_or(|owner| owner == pane_id);
        let stream_free = self
            .pane_by_stream
            .get(&info.stream_id)
            .is_none_or(|owner| owner == pane_id);
        if !(reference_free && stream_free) {
            return Err(Error::Invalid("stream identity is already in use"));
        }
        self.remove(pane_id);
        self.positions.insert(
            pane_id.clone(),
            Position {
                stream_id: info.stream_id.clone(),
                reference: info.binary_pane_ref,
                generation: info.generation,
                next: None,
                sizes: VecDeque::new(),
                replaying: false,
            },
        );
        self.pane_by_reference
            .insert(info.binary_pane_ref, pane_id.clone());
        self.pane_by_stream
            .insert(info.stream_id.clone(), pane_id.clone());
        Ok(())
    }

    /// The pane that owns a stream index entry, with its position, if both still exist.
    fn tracked(&mut self, owner: Option<String>) -> Option<(String, &mut Position)> {
        let pane_id = owner?;
        let position = self.positions.get_mut(&pane_id)?;
        Some((pane_id, position))
    }

    /// Runs a replay event against the position of the stream it names. `step` says whether
    /// the event changed what the pane shows, and then `output` tells the pane so.
    fn replay(
        &mut self,
        stream_id: &str,
        step: impl FnOnce(&mut Position) -> Result<bool>,
        output: fn(String) -> StreamOutput,
    ) -> Result<Option<StreamOutput>> {
        let owner = self.pane_by_stream.get(stream_id).cloned();
        let Some((pane_id, position)) = self.tracked(owner) else {
            return Ok(None);
        };
        Ok(step(position)?.then(|| output(pane_id)))
    }

    /// Binary output, in order. Frames of a reference nobody subscribed to are ignored.
    pub fn accept(
        &mut self,
        reference: u32,
        generation: u32,
        offset: u64,
        bytes: Vec<u8>,
    ) -> Result<Vec<StreamOutput>> {
        let owner = self.pane_by_reference.get(&reference).cloned();
        let Some((pane_id, position)) = self.tracked(owner) else {
            return Ok(Vec::new());
        };
        position.accept(generation, offset, bytes.len())?;
        Ok(position.stretches(&pane_id, bytes))
    }

    /// The size of the output changes where `event` says.
    pub fn resized(&mut self, event: &StreamResizedEvent) -> Result<()> {
        let owner = self.pane_by_stream.get(&event.stream_id).cloned();
        if let Some((_, position)) = self.tracked(owner)
            && event.generation == position.generation
        {
            position.expect_size(&event.size)?;
        }
        Ok(())
    }

    pub fn start(&mut self, event: &StreamReplayStartEvent) -> Result<Option<StreamOutput>> {
        self.replay(
            &event.stream_id,
            |position| position.start(event),
            |pane_id| StreamOutput::Reset { pane_id },
        )
    }

    pub fn gap(&mut self, event: &StreamGapEvent) -> Result<Option<StreamOutput>> {
        self.replay(
            &event.stream_id,
            |position| position.gap(event),
            |pane_id| StreamOutput::Gap { pane_id },
        )
    }

    pub fn finish(&mut self, event: &StreamReplayDoneEvent) -> Result<Option<StreamOutput>> {
        let owner = self.pane_by_stream.get(&event.stream_id).cloned();
        let Some((pane_id, position)) = self.tracked(owner) else {
            return Ok(None);
        };
        if position.next.map(|next| next.to_string()).as_deref() != Some(&event.next_offset) {
            return Err(Error::Invalid("replay ended at an unexpected offset"));
        }
        position.replaying = false;
        let size = None;
        Ok(Some(StreamOutput::WrittenAt { pane_id, size }))
    }

    /// Forgets a pane's stream, as its position must not outlive the pane.
    pub fn remove(&mut self, pane_id: &str) {
        let Some(position) = self.positions.remove(pane_id) else {
            return;
        };
        if self
            .pane_by_reference
            .get(&position.reference)
            .map(String::as_str)
            == Some(pane_id)
        {
            self.pane_by_reference.remove(&position.reference);
        }
        if self
            .pane_by_stream
            .get(&position.stream_id)
            .map(String::as_str)
            == Some(pane_id)
        {
            self.pane_by_stream.remove(&position.stream_id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(pane: &str, stream: &str, reference: u32) -> StreamInfo {
        StreamInfo {
            stream_id: stream.into(),
            pane_id: pane.into(),
            generation: 3,
            first_retained_offset: "0".into(),
            next_offset: "0".into(),
            binary_pane_ref: reference,
        }
    }

    fn start(stream: &str, from: u64, to: u64, reset: bool) -> StreamReplayStartEvent {
        StreamReplayStartEvent {
            stream_id: stream.into(),
            generation: 3,
            from_offset: from.to_string(),
            to_offset: to.to_string(),
            reset,
            sizes: None,
        }
    }

    #[test]
    fn replay_then_live_bytes_arrive_in_order() {
        let mut streams = TerminalStreams::default();
        streams.install(&info("p1", "s1", 7)).unwrap();
        let reset = streams.start(&start("s1", 0, 4, true)).unwrap();
        assert_eq!(
            reset,
            Some(StreamOutput::Reset {
                pane_id: "p1".into()
            })
        );
        let first = streams.accept(7, 3, 0, b"ab".to_vec()).unwrap();
        assert_eq!(
            first,
            [StreamOutput::Bytes {
                pane_id: "p1".into(),
                bytes: b"ab".to_vec()
            }]
        );
        streams.accept(7, 3, 2, b"cd".to_vec()).unwrap();
        streams
            .finish(&StreamReplayDoneEvent {
                stream_id: "s1".into(),
                next_offset: "4".into(),
            })
            .unwrap();
    }

    fn size(from: u64, cols: u32, rows: u32) -> StreamSize {
        StreamSize {
            from_offset: from.to_string(),
            cols,
            rows,
        }
    }

    /// What the pane is told: a size as `rows` by `columns`, or its output.
    fn told(outputs: &[StreamOutput]) -> Vec<String> {
        let one = |output: &StreamOutput| match output {
            StreamOutput::Bytes { bytes, .. } => String::from_utf8(bytes.clone()).unwrap(),
            StreamOutput::WrittenAt { size, .. } => format!("{size:?}"),
            StreamOutput::Resized { size, .. } => format!("live {size:?}"),
            other => format!("{other:?}"),
        };
        outputs.iter().map(one).collect()
    }

    #[test]
    fn a_replay_says_each_size_where_its_output_begins() {
        let mut streams = TerminalStreams::default();
        streams.install(&info("p1", "s1", 7)).unwrap();
        let mut replay = start("s1", 10, 30, true);
        // One from before the frame, one inside it, and one at its end.
        replay.sizes = Some(vec![size(5, 80, 24), size(12, 100, 30), size(14, 56, 40)]);
        streams.start(&replay).unwrap();
        let first = streams.accept(7, 3, 10, b"abcd".to_vec()).unwrap();
        assert_eq!(
            told(&first),
            ["Some((24, 80))", "ab", "Some((30, 100))", "cd"]
        );
        let second = streams.accept(7, 3, 14, b"ef".to_vec()).unwrap();
        assert_eq!(told(&second), ["Some((40, 56))", "ef"]);

        // The size changes while the replay is on its way, and the end of it says so.
        let changed = |from, cols| StreamResizedEvent {
            stream_id: "s1".into(),
            generation: 3,
            size: size(from, cols, 40),
        };
        streams.resized(&changed(17, 90)).unwrap();
        let third = streams.accept(7, 3, 16, b"gh".to_vec()).unwrap();
        assert_eq!(told(&third), ["g", "Some((40, 90))", "h"]);

        // The engine no longer has a part: the sizes in it are passed over with it.
        streams.resized(&changed(19, 70)).unwrap();
        streams.resized(&changed(20, 60)).unwrap();
        let gap = StreamGapEvent {
            stream_id: "s1".into(),
            from_offset: "18".into(),
            to_offset: "28".into(),
        };
        streams.gap(&gap).unwrap();
        let last = streams.accept(7, 3, 28, b"ij".to_vec()).unwrap();
        assert_eq!(told(&last), ["Some((40, 70))", "Some((40, 60))", "ij"]);
        let done = StreamReplayDoneEvent {
            stream_id: "s1".into(),
            next_offset: "30".into(),
        };
        let over = streams.finish(&done).unwrap();
        assert_eq!(told(&[over.unwrap()]), ["None"]);

        // One of another generation is of a process that is gone.
        let mut stale = changed(30, 45);
        stale.generation = 2;
        streams.resized(&stale).unwrap();
        let live = streams.accept(7, 3, 30, b"k".to_vec()).unwrap();
        assert_eq!(told(&live), ["k"]);
        streams.resized(&changed(31, 50)).unwrap();
        let live = streams.accept(7, 3, 31, b"l".to_vec()).unwrap();
        assert_eq!(told(&live), ["live (40, 50)", "l"]);
    }

    #[test]
    fn sizes_past_the_end_wait_and_the_oldest_give_way() {
        let mut streams = TerminalStreams::default();
        streams.install(&info("p1", "s1", 7)).unwrap();
        let mut replay = start("s1", 0, 4, true);
        // One begins inside the replay, and the rest at places its output never reaches.
        let mut sizes = vec![size(2, 80, 24)];
        sizes.extend((100..200).map(|from| size(from, u32::try_from(from).unwrap(), 24)));
        replay.sizes = Some(sizes);
        streams.start(&replay).unwrap();
        assert_eq!(streams.positions["p1"].sizes.len(), MOST_WAITING);
        let oldest = 200 - MOST_WAITING;
        let bytes = streams.accept(7, 3, 0, b"abcd".to_vec()).unwrap();
        assert_eq!(
            told(&bytes),
            [
                "ab".to_owned(),
                format!("Some((24, {oldest}))"),
                "cd".into()
            ]
        );
        // Two that begin at one place are one: the last.
        for cols in [60, 61] {
            streams
                .resized(&StreamResizedEvent {
                    stream_id: "s1".into(),
                    generation: 3,
                    size: size(300, cols, 24),
                })
                .unwrap();
        }
        assert_eq!(streams.positions["p1"].sizes.back(), Some(&(300, (24, 61))));
        assert!(streams.positions["p1"].sizes.len() <= MOST_WAITING);
    }

    #[test]
    fn a_size_no_pane_has_is_brought_within_what_one_can() {
        let sized = |cols, rows| size_of(&size(0, cols, rows)).unwrap().1;
        assert_eq!(sized(65_535, u32::MAX), (1000, 1000));
        assert_eq!(sized(0, 40), (40, 1));
    }

    #[test]
    fn out_of_order_or_stale_generation_frames_are_refused() {
        let mut streams = TerminalStreams::default();
        streams.install(&info("p1", "s1", 7)).unwrap();
        streams.start(&start("s1", 0, 0, true)).unwrap();
        assert!(streams.accept(7, 3, 5, vec![1]).is_err());
        assert!(streams.accept(7, 2, 0, vec![1]).is_err());
    }

    #[test]
    fn frames_of_unknown_references_are_ignored() {
        let mut streams = TerminalStreams::default();
        assert_eq!(streams.accept(9, 1, 0, vec![1]).unwrap(), []);
    }

    #[test]
    fn interleaved_streams_stay_with_their_panes() {
        let mut streams = TerminalStreams::default();
        streams.install(&info("p1", "s1", 1)).unwrap();
        streams.install(&info("p2", "s2", 2)).unwrap();
        streams.start(&start("s1", 0, 0, true)).unwrap();
        streams.start(&start("s2", 0, 0, true)).unwrap();
        let second = streams.accept(2, 3, 0, b"x".to_vec()).unwrap();
        assert_eq!(
            second,
            [StreamOutput::Bytes {
                pane_id: "p2".into(),
                bytes: b"x".to_vec()
            }]
        );
        let first = streams.accept(1, 3, 0, b"y".to_vec()).unwrap();
        assert_eq!(
            first,
            [StreamOutput::Bytes {
                pane_id: "p1".into(),
                bytes: b"y".to_vec()
            }]
        );
    }

    #[test]
    fn a_reference_cannot_be_claimed_by_two_panes() {
        let mut streams = TerminalStreams::default();
        streams.install(&info("p1", "s1", 1)).unwrap();
        assert!(streams.install(&info("p2", "s2", 1)).is_err());
    }

    #[test]
    fn gap_skips_unretained_output_and_reports_it_once() {
        let mut streams = TerminalStreams::default();
        streams.install(&info("p1", "s1", 1)).unwrap();
        streams.start(&start("s1", 0, 0, true)).unwrap();
        let gap = StreamGapEvent {
            stream_id: "s1".into(),
            from_offset: "0".into(),
            to_offset: "10".into(),
        };
        assert_eq!(
            streams.gap(&gap).unwrap(),
            Some(StreamOutput::Gap {
                pane_id: "p1".into()
            })
        );
        streams.accept(1, 3, 10, vec![1]).unwrap();
    }

    #[test]
    fn continuing_replay_must_start_where_the_last_one_ended() {
        let mut streams = TerminalStreams::default();
        streams.install(&info("p1", "s1", 1)).unwrap();
        streams.start(&start("s1", 0, 2, true)).unwrap();
        streams.accept(1, 3, 0, b"ab".to_vec()).unwrap();
        assert!(streams.start(&start("s1", 5, 6, false)).is_err());
        assert_eq!(streams.start(&start("s1", 2, 4, false)).unwrap(), None);
    }

    #[test]
    fn removed_panes_release_their_identity() {
        let mut streams = TerminalStreams::default();
        streams.install(&info("p1", "s1", 1)).unwrap();
        streams.remove("p1");
        // Its reference and stream id are free for another pane, and its frames are ignored.
        assert_eq!(streams.accept(1, 1, 0, b"x".to_vec()).unwrap(), []);
        streams.install(&info("p2", "s2", 1)).unwrap();
    }
}
