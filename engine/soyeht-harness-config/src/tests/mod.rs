//! Both formats against the files of `tests/fixtures`.

mod json;
mod toml;

use std::path::PathBuf;

use crate::{Additions, Insertion, Outcome, Record, Refusal, Signature, State};
use crate::{insert, remove, state};

/// A program path with a space, as on the Mac and on Windows.
const PROGRAM: &str = "/opt/Soyeht Next/bin/soyeht";
const SERVER: &str = "/opt/Soyeht Next/bin/soyeht-mcp";
const MARKER: &str = "__session-hook";

fn ours() -> Vec<Signature> {
    vec![
        Signature {
            program: PROGRAM.to_owned(),
            marker: Some(MARKER.to_owned()),
        },
        Signature {
            program: SERVER.to_owned(),
            marker: None,
        },
    ]
}

fn fixture(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    std::fs::read(&path).unwrap()
}

fn inserted(file: Option<&[u8]>, additions: &Additions) -> Insertion {
    insert(file, additions, &ours()).unwrap()
}

/// The file after a removal by record, which must keep nothing.
fn removed(file: &[u8], record: &Record) -> Outcome {
    let removal = remove(file, record).unwrap();
    assert_eq!(removal.kept, [], "{}", String::from_utf8_lossy(file));
    removal.outcome
}

fn written(outcome: Outcome) -> String {
    match outcome {
        Outcome::Write(bytes) => String::from_utf8(bytes).unwrap(),
        Outcome::Delete => panic!("expected a file to write"),
    }
}

/// `new` without the added bytes, which must be `old`: nothing outside them moved.
fn assert_only_added(old: &[u8], insertion: &Insertion, name: &str) {
    let mark = insertion.bytes.len() - crate::text::without_mark(&insertion.bytes).len();
    let mut rest = insertion.bytes.clone();
    for range in insertion.added.iter().rev() {
        rest.drain(range.start + mark..range.end + mark);
    }
    assert_eq!(rest, old, "{name}");
}

/// Insert, then everything the record promises: intact, never doubled, and the way back.
fn round_trip(file: &[u8], additions: &Additions, name: &str) -> Insertion {
    let insertion = inserted(Some(file), additions);
    assert_only_added(file, &insertion, name);
    // The record is what the caller stores, so everything below uses it as read back.
    let stored = serde_json::to_string(&insertion.record).unwrap();
    let record: &Record = &serde_json::from_str(&stored).unwrap();
    assert_eq!(*record, insertion.record, "{name}");
    assert_eq!(state(&insertion.bytes, record), Ok(State::Intact), "{name}");
    assert_eq!(state(file, record), Ok(State::Missing), "{name}");
    let again: Result<Insertion, Refusal> = insert(Some(&insertion.bytes), additions, &ours());
    assert_eq!(
        again.map_err(|refusal| refusal.reason),
        Err(crate::Reason::AlreadyPresent),
        "{name}"
    );
    let back = removed(&insertion.bytes, record);
    assert_eq!(back, Outcome::Write(file.to_vec()), "{name}");
    insertion
}

/// A fixture there and back. A blank one is not yet a document, so only the way back is checked.
fn there_and_back(file: &[u8], additions: &Additions, name: &str) -> Insertion {
    if !file.trim_ascii().is_empty() {
        return round_trip(file, additions, name);
    }
    let insertion = inserted(Some(file), additions);
    let back = removed(&insertion.bytes, &insertion.record);
    assert_eq!(back, Outcome::Write(file.to_vec()), "{name}");
    insertion
}

/// Every mix of indentation, line ending, final newline and mark, over `shapes` written with an
/// indent of two and line feeds.
fn variants(shapes: &[&str]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    for shape in shapes {
        for unit in ["  ", "    ", "\t"] {
            for end in ["\n", "\r\n"] {
                for (last, mark) in [(true, ""), (false, ""), (true, "\u{feff}")] {
                    let mut text = shape.replace("  ", unit).replace('\n', end);
                    if last {
                        text.push_str(end);
                    }
                    out.push(format!("{mark}{text}").into_bytes());
                }
            }
        }
    }
    out
}
