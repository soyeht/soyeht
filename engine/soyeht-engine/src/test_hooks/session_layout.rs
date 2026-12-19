//! The test declaration of where a harness keeps its session files (contract 26, section 6.2): the
//! marker `test-session-layout` holds it as JSON, so a test can have the fake agent's sessions
//! travel in a move.

use crate::{Layout, SessionFile, same_version};
use serde::Deserialize;
use std::path::{Path, PathBuf};

pub(super) const MARKER: &str = "test-session-layout";

#[derive(Deserialize)]
struct Spec {
    harness: String,
    sessions: PathBuf,
    files: Vec<File>,
    /// `same` accepts a source of the version the target runs, `never` accepts none.
    accepts: String,
}

#[derive(Deserialize)]
struct File {
    name: String,
    required: bool,
    #[serde(default)]
    grants: bool,
}

fn never(_: &str, _: &str) -> bool {
    false
}

/// The layout the marker in `directory` declares for `harness`, if it declares one. The names it
/// holds are kept for as long as the process runs: this is the test engine.
pub(super) fn of(directory: &Path, harness: &str) -> Option<Layout> {
    let text = std::fs::read(directory.join(MARKER)).ok()?;
    // A marker that is not a declaration is the same as no marker.
    let spec: Spec = serde_json::from_slice(&text).ok()?;
    if spec.harness != harness {
        return None;
    }
    let files: Vec<SessionFile> = spec
        .files
        .into_iter()
        .map(|file| SessionFile {
            name: Box::leak(file.name.into_boxed_str()),
            required: file.required,
            grants: file.grants,
        })
        .collect();
    Some(Layout {
        name: "test-adapter",
        sessions: spec.sessions,
        files: Box::leak(files.into_boxed_slice()),
        rewrite: None,
        accepts: if spec.accepts == "same" {
            same_version
        } else {
            never
        },
    })
}
