//! Moving a live agent session to another computer (contract 26, ADR 0187), the source's side.
//!
//! The engine here knows nothing of the engine the session goes to: a client carries the move
//! and calls each side with the methods of the `move` family. Every step that reads a folder
//! runs git off the Core lock (ADR 0079), through `soyeht_vcs::carry`, which takes every limit
//! and name from the generated `soyeht_protocol` code.

mod check;
mod repo_key;

use crate::{
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
};
use serde_json::Value;
use soyeht_protocol::{limits, method, move_rules::SECRET_NAMES};
use soyeht_vcs::carry::{Author, Limits, Rules};
use std::time::Duration;

/// The longest one git command of a move may run.
const GIT_DEADLINE: Duration = Duration::from_secs(60);
/// What one git command of a move may print: the names of every file of a large project.
const GIT_OUTPUT_BYTES: usize = 16 << 20;
/// The longest a fetch from the target's own origin may take; the source never fetches.
const FETCH_DEADLINE: Duration = Duration::from_secs(120);

pub(crate) fn handles(method: &str) -> bool {
    method == method::MOVE_CHECK
}

/// The rules every git call of a move obeys: the generated limits and secret names, and the
/// identity the commits of the work are by (a person may have none configured).
pub(crate) fn rules() -> Rules {
    let limits = Limits {
        file_bytes: limits::MOVE_FILE_BYTES as u64,
        git_bytes: limits::MOVE_GIT_BYTES as u64,
        listed_files: limits::MOVE_LISTED_FILES,
        listed_name_bytes: limits::MOVE_LISTED_NAME_BYTES,
        command: soyeht_process::Limits::new(GIT_DEADLINE, GIT_OUTPUT_BYTES),
        fetch_timeout: FETCH_DEADLINE,
    };
    let author = Author {
        name: "Soyeht".into(),
        email: "move@soyeht.invalid".into(),
    };
    // The module asks the file system whether names fold case, in the folder it works in.
    Rules::new(limits, author, SECRET_NAMES, None)
}

/// Routes a request of the `move` family.
pub(crate) fn request(core: &mut Core, method: &str, params: &Value) -> Result<Outcome> {
    match method {
        method::MOVE_CHECK => check::check(core, params),
        _ => Err(errors::invalid("Method unavailable")),
    }
}
