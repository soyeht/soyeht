#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use soyeht_editor::{EditHistory, EditStep, Error, GROUP_MS, HistoryDirection, TextBuffer};
use soyeht_protocol::{TextEdit, TextPosition, TextRange};
use support::{edit, position};

/// One open document as the engine holds it: text, revision and history.
struct Doc {
    buffer: TextBuffer,
    history: EditHistory,
    revision: u64,
}

impl Doc {
    fn new(text: &str) -> Self {
        Self {
            buffer: TextBuffer::new(text),
            history: EditHistory::default(),
            revision: 1,
        }
    }

    fn write(&mut self, edits: &[TextEdit], now_ms: i64) {
        let step = EditStep::record(&mut self.buffer, edits).unwrap().step;
        self.history
            .record(self.revision, self.revision + 1, step, now_ms);
        self.revision += 1;
    }

    fn replay(&mut self, direction: HistoryDirection) -> Option<TextPosition> {
        let replay = self
            .history
            .replay(direction, self.revision, &mut self.buffer)
            .unwrap()?;
        self.history.commit(direction, self.revision + 1);
        self.revision += 1;
        replay.cursor
    }

    fn can(&self, direction: HistoryDirection) -> bool {
        self.history.can_replay(direction, self.revision)
    }

    fn text(&self) -> String {
        self.buffer.text()
    }
}

#[test]
fn a_typing_burst_undoes_as_one_unit_and_redoes_back() {
    let mut doc = Doc::new("fn main() {}\n");
    for (index, character) in ["l", "e", "t"].into_iter().enumerate() {
        let column = 11 + index as u32;
        doc.write(
            &[edit((0, column), (0, column), character)],
            1_000 + index as i64 * 50,
        );
    }
    assert_eq!(doc.text(), "fn main() {let}\n");

    assert_eq!(doc.replay(HistoryDirection::Undo), Some(position(0, 11)));
    assert_eq!(doc.text(), "fn main() {}\n");
    assert!(!doc.can(HistoryDirection::Undo));

    assert_eq!(doc.replay(HistoryDirection::Redo), Some(position(0, 14)));
    assert_eq!(doc.text(), "fn main() {let}\n");
    assert!(!doc.can(HistoryDirection::Redo));
}

#[test]
fn a_pause_starts_a_new_transaction_and_new_edits_drop_redo() {
    let mut doc = Doc::new("ab");
    doc.write(&[edit((0, 2), (0, 2), "c")], 0);
    doc.write(&[edit((0, 3), (0, 3), "d")], GROUP_MS + 1);
    doc.replay(HistoryDirection::Undo);
    assert_eq!(doc.text(), "abc");
    assert!(doc.can(HistoryDirection::Redo));

    doc.write(&[edit((0, 0), (0, 0), "x")], GROUP_MS + 2);
    assert!(!doc.can(HistoryDirection::Redo));
    doc.replay(HistoryDirection::Undo);
    assert_eq!(doc.text(), "abc");
    doc.replay(HistoryDirection::Undo);
    assert_eq!(doc.text(), "ab");
}

#[test]
fn multi_cursor_unicode_and_multiline_edits_restore_exactly() {
    let original = "😀 one\ntwo three\nfour";
    let mut doc = Doc::new(original);
    doc.write(
        &[
            edit((0, 3), (1, 3), "ONE\nTWO\nTWO"),
            edit((1, 4), (1, 9), ""),
            edit((2, 0), (2, 4), "4"),
        ],
        0,
    );
    assert_eq!(doc.text(), "😀 ONE\nTWO\nTWO \n4");
    doc.write(&[edit((0, 0), (0, 2), "")], 10);
    assert_eq!(doc.text(), " ONE\nTWO\nTWO \n4");

    doc.replay(HistoryDirection::Undo);
    assert_eq!(doc.text(), "😀 ONE\nTWO\nTWO \n4");
    doc.replay(HistoryDirection::Undo);
    assert_eq!(doc.text(), original);
    doc.replay(HistoryDirection::Redo);
    assert_eq!(doc.text(), "😀 ONE\nTWO\nTWO \n4");
    doc.replay(HistoryDirection::Redo);
    assert_eq!(doc.text(), " ONE\nTWO\nTWO \n4");
}

#[test]
fn non_contiguous_edits_and_backspace_bursts_split_by_place_and_kind() {
    let mut doc = Doc::new("alpha beta\ngamma");
    // Offline replay: rapid edits in different places stay separate steps.
    doc.write(&[edit((0, 0), (0, 0), "1")], 0);
    doc.write(&[edit((0, 6), (0, 6), "2")], 5);
    doc.write(&[edit((1, 0), (1, 0), "3")], 10);
    assert_eq!(doc.text(), "1alpha2 beta\n3gamma");

    // Contiguous Backspace joins, then a switch to typing starts a new step.
    doc.write(&[edit((1, 5), (1, 6), "")], 15);
    doc.write(&[edit((1, 4), (1, 5), "")], 20);
    doc.write(&[edit((1, 4), (1, 4), "!")], 25);
    assert_eq!(doc.text(), "1alpha2 beta\n3gam!");

    doc.replay(HistoryDirection::Undo);
    assert_eq!(doc.text(), "1alpha2 beta\n3gam");
    doc.replay(HistoryDirection::Undo);
    assert_eq!(doc.text(), "1alpha2 beta\n3gamma");
    doc.replay(HistoryDirection::Undo);
    assert_eq!(doc.text(), "1alpha2 beta\ngamma");
    doc.replay(HistoryDirection::Undo);
    assert_eq!(doc.text(), "1alpha beta\ngamma");
    doc.replay(HistoryDirection::Undo);
    assert_eq!(doc.text(), "alpha beta\ngamma");
}

#[test]
fn line_breaks_and_pastes_end_the_current_step() {
    let mut doc = Doc::new("");
    doc.write(&[edit((0, 0), (0, 0), "a")], 0);
    doc.write(&[edit((0, 1), (0, 1), "b")], 10);
    doc.write(&[edit((0, 2), (0, 2), "\n")], 20);
    doc.write(&[edit((1, 0), (1, 0), "c")], 30);
    doc.write(&[edit((1, 1), (1, 1), "d")], 40);
    let pasted = "pasted text longer than a keystroke";
    let end = 2 + pasted.len() as u32;
    doc.write(&[edit((1, 2), (1, 2), pasted)], 50);
    doc.write(&[edit((1, end), (1, end), "!")], 60);

    doc.replay(HistoryDirection::Undo);
    assert_eq!(doc.text(), format!("ab\ncd{pasted}"));
    doc.replay(HistoryDirection::Undo);
    assert_eq!(doc.text(), "ab\ncd");
    doc.replay(HistoryDirection::Undo);
    assert_eq!(doc.text(), "ab\n");
    doc.replay(HistoryDirection::Undo);
    assert_eq!(doc.text(), "ab");
    doc.replay(HistoryDirection::Undo);
    assert_eq!(doc.text(), "");
}

#[test]
fn an_unrecorded_change_invalidates_the_history_instead_of_replaying_stale_positions() {
    let mut doc = Doc::new("alpha");
    doc.write(&[edit((0, 5), (0, 5), "!")], 0);
    assert!(doc.can(HistoryDirection::Undo));

    // A disk reload or agent review moves the revision without a recorded step.
    doc.revision += 1;
    doc.buffer = TextBuffer::new("something else entirely");
    assert_eq!(doc.replay(HistoryDirection::Undo), None);
    assert_eq!(doc.text(), "something else entirely");

    doc.write(&[edit((0, 0), (0, 0), ">")], 10);
    doc.replay(HistoryDirection::Undo);
    assert_eq!(doc.text(), "something else entirely");
    assert!(!doc.can(HistoryDirection::Undo));
}

#[test]
fn no_op_writes_keep_the_history_pinned_to_the_new_revision() {
    let mut doc = Doc::new("x");
    doc.write(&[edit((0, 1), (0, 1), "y")], 0);
    doc.write(&[edit((0, 0), (0, 0), "")], 5_000);
    doc.replay(HistoryDirection::Undo);
    assert_eq!(doc.text(), "x");
}

#[test]
fn restoring_a_deletion_larger_than_one_wire_edit_is_allowed() {
    let large = "z".repeat(soyeht_protocol::limits::EDITOR_EDIT_BYTES + 1);
    let mut doc = Doc::new(&large);
    let end = u32::try_from(large.len()).unwrap();
    doc.write(&[edit((0, 0), (0, end), "")], 0);
    assert_eq!(doc.text(), "");
    doc.replay(HistoryDirection::Undo);
    assert_eq!(doc.text(), large);
}

#[test]
fn a_cut_and_a_joined_line_are_steps_of_their_own() {
    let mut doc = Doc::new("alpha\nbeta\ngamma");
    doc.write(&[edit((2, 4), (2, 5), "")], 0);
    doc.write(&[edit((1, 0), (2, 4), "")], 10);
    doc.write(&[edit((0, 5), (1, 0), "")], 20);
    doc.write(&[edit((0, 4), (0, 5), "")], 30);
    for before in [
        "alpha",
        "alpha\n",
        "alpha\nbeta\ngamm",
        "alpha\nbeta\ngamma",
    ] {
        doc.replay(HistoryDirection::Undo);
        assert_eq!(doc.text(), before);
    }
}

#[test]
fn what_is_typed_after_an_undo_starts_a_step() {
    let mut doc = Doc::new("");
    doc.write(&[edit((0, 0), (0, 0), "a")], 0);
    doc.write(&[edit((0, 1), (0, 1), "\n")], 10);
    doc.replay(HistoryDirection::Undo);
    doc.write(&[edit((0, 1), (0, 1), "b")], 100);
    doc.replay(HistoryDirection::Undo);
    assert_eq!(doc.text(), "a");
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 as usize
    }

    fn below(&mut self, bound: usize) -> usize {
        if bound == 0 { 0 } else { self.next() % bound }
    }
}

#[test]
fn batch_edits_match_one_by_one_over_seeded_random_edits() {
    let pieces = ["a", "bc", "é", "😀", "\n", "\r\n", " "];
    let replacements = ["", "x", "😀", "a\nb", "\r\n", "é\n😀\n"];
    let mut rng = Rng(0x5EED_CAFE_1234_5678);

    for _ in 0..40 {
        let mut original = String::new();
        for _ in 0..(5 + rng.below(40)) {
            original.push_str(pieces[rng.below(pieces.len())]);
        }
        let boundaries: Vec<usize> = original
            .char_indices()
            .map(|(index, _)| index)
            .chain(std::iter::once(original.len()))
            .collect();
        let template = TextBuffer::new(original.as_str());
        let mut sorted = Vec::new();
        let mut cursor = 0;
        for _ in 0..(1 + rng.below(12)) {
            if cursor >= boundaries.len() {
                break;
            }
            let start_idx = cursor + rng.below((boundaries.len() - cursor).min(4));
            let end_idx = start_idx + rng.below((boundaries.len() - start_idx).min(4));
            let start = template.position_at_byte(boundaries[start_idx]).unwrap();
            let end = template.position_at_byte(boundaries[end_idx]).unwrap();
            sorted.push(TextEdit {
                range: TextRange { start, end },
                text: replacements[rng.below(replacements.len())].into(),
            });
            // Each begins after the last one began, so their order is the same however they come.
            cursor = end_idx.max(start_idx + 1);
        }
        let mut shuffled = sorted.clone();
        for i in (1..shuffled.len()).rev() {
            let j = rng.below(i + 1);
            shuffled.swap(i, j);
        }

        let mut ordered = shuffled.clone();
        ordered.sort_by_key(|item| template.byte_at(&item.range.start).unwrap());
        let mut single = TextBuffer::new(original.as_str());
        let mut expected_applied = Vec::with_capacity(ordered.len());
        for item in ordered.iter().rev() {
            expected_applied.push(single.apply(item).unwrap());
        }
        expected_applied.reverse();

        let mut batch = Doc::new(&original);
        let recorded = EditStep::record(&mut batch.buffer, &shuffled).unwrap();
        assert_eq!(batch.text(), single.text());
        assert_eq!(batch.buffer.line_count(), single.line_count());
        for line in 0..single.line_count() {
            assert_eq!(batch.buffer.line(line).unwrap(), single.line(line).unwrap());
        }
        assert_eq!(recorded.applied, expected_applied);

        batch.history.record(1, 2, recorded.step, 100);
        batch.revision = 2;
        let edited = batch.text();
        if edited != original {
            batch.replay(HistoryDirection::Undo);
            assert_eq!(batch.text(), original);
            batch.replay(HistoryDirection::Redo);
            assert_eq!(batch.text(), edited);
        }
    }

    let mut buffer = TextBuffer::new("abc\ndef");
    assert_eq!(
        buffer.apply_all(&[edit((0, 0), (0, 2), "x"), edit((0, 1), (0, 3), "y")]),
        Err(Error::OverlappingEdits)
    );
    assert_eq!(
        buffer.apply_all(&[edit((9, 0), (9, 0), "x")]),
        Err(Error::InvalidPosition)
    );
    assert_eq!(buffer.text(), "abc\ndef");
}

#[test]
fn ten_thousand_edits_apply_and_undo_cleanly() {
    let lines = 10_000;
    let original: String = (0..lines).map(|i| format!("line {i}\n")).collect();
    let edits: Vec<TextEdit> = (0..lines)
        .map(|i| edit((i as u32, 0), (i as u32, 4), "LINE"))
        .collect();
    let mut doc = Doc::new(&original);
    let step = EditStep::record_command(&mut doc.buffer, &edits)
        .unwrap()
        .step;
    doc.history.record(1, 2, step, 100);
    doc.revision = 2;

    let expected: String = (0..lines).map(|i| format!("LINE {i}\n")).collect();
    assert_eq!(doc.buffer.line_count(), lines + 1);
    assert_eq!(doc.text(), expected);

    let steps = [
        (HistoryDirection::Undo, &original),
        (HistoryDirection::Redo, &expected),
    ];
    for (direction, text) in steps {
        doc.replay(direction);
        assert_eq!(doc.text(), *text);
    }
}

#[test]
fn a_single_transaction_over_the_byte_budget_stays_undoable() {
    let chunk = "a".repeat(9 << 20);
    let replacement = "b".repeat(9 << 20);
    let mut doc = Doc::new(&chunk);
    doc.write(&[edit((0, 0), (0, 0), "!")], 0);
    let end = u32::try_from(chunk.len() + 1).unwrap();
    let step = EditStep::record_command(&mut doc.buffer, &[edit((0, 0), (0, end), &replacement)])
        .unwrap()
        .step;
    doc.history
        .record(doc.revision, doc.revision + 1, step, 1_000);
    doc.revision += 1;

    assert!(doc.can(HistoryDirection::Undo));
    assert!(doc.replay(HistoryDirection::Undo).is_some());
    assert_eq!(doc.text(), format!("!{chunk}"));
    assert!(!doc.can(HistoryDirection::Undo));
}

#[test]
fn zero_width_edit_at_start_of_replacement_records_and_undoes_in_either_order() {
    let insert = edit((0, 0), (0, 0), "Y");
    let replace = edit((0, 0), (0, 5), "X");
    for batch in [[insert.clone(), replace.clone()], [replace, insert]] {
        let mut doc = Doc::new("hello world");
        doc.write(&batch, 0);
        assert_eq!(doc.text(), "YX world");
        doc.replay(HistoryDirection::Undo);
        assert_eq!(doc.text(), "hello world");
        doc.replay(HistoryDirection::Redo);
        assert_eq!(doc.text(), "YX world");
    }
}
