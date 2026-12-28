//! The words of a move (contract 26, sections 9.5 and 10.2): the texts of `x-clientPolicy` with
//! their `{...}` filled by one function, which `contracts/vectors/move.json` tests, so the Mac, the
//! Windows and Linux app and the phone say the same sentence.

use super::carrier::End;
use crate::{attachments::file_size, usage::duration_text};
use soyeht_protocol::{
    MoveFinding, MovePhase, MoveRefusal, MoveSummary, MoveWarning, MoveWarningKind,
    client_policy::{
        MOVE_AGO, MOVE_AGO_NOW, MOVE_ARRIVED, MOVE_ARRIVED_NO_TIME, MOVE_DONE, MOVE_FACTS,
        MOVE_MEMORY_NATIVE, MOVE_MEMORY_PACKAGE, MOVE_PROGRESS_CLONING, MOVE_PROGRESS_PACKING,
        MOVE_PROGRESS_SENDING, MOVE_PROGRESS_STARTING, MOVE_PROGRESS_STOPPING,
        MOVE_PROGRESS_UNPACKING, MOVE_RECORD, MOVE_REFUSAL_ALREADY_MOVED,
        MOVE_REFUSAL_ALREADY_MOVING, MOVE_REFUSAL_BASE_MISSING, MOVE_REFUSAL_CHANGED_SINCE_PREPARE,
        MOVE_REFUSAL_CLONE_FAILED, MOVE_REFUSAL_CONFLICTS, MOVE_REFUSAL_DETACHED_HEAD,
        MOVE_REFUSAL_ENGINE_TOO_OLD, MOVE_REFUSAL_FOLDER_NOT_TRUSTED, MOVE_REFUSAL_GIT_BUSY,
        MOVE_REFUSAL_HARNESS_NEEDS_LOGIN, MOVE_REFUSAL_HARNESS_NOT_INSTALLED,
        MOVE_REFUSAL_HAS_HELPERS, MOVE_REFUSAL_LEASE_RUNNING, MOVE_REFUSAL_LFS_UNPUSHED,
        MOVE_REFUSAL_NESTED_REPOSITORY, MOVE_REFUSAL_NO_COMMITS, MOVE_REFUSAL_NO_ORIGIN,
        MOVE_REFUSAL_NO_REPOSITORY, MOVE_REFUSAL_NO_SPACE, MOVE_REFUSAL_NOT_AN_AGENT_PANE,
        MOVE_REFUSAL_OTHER, MOVE_REFUSAL_OWNS_TASK, MOVE_REFUSAL_PUSH_FAILED,
        MOVE_REFUSAL_REPOSITORY_NOT_FOUND, MOVE_REFUSAL_SUBMODULE_UNPUSHED, MOVE_REFUSAL_TOO_LARGE,
        MOVE_REFUSAL_TOO_MANY_MOVES, MOVE_REFUSAL_TURN_RUNNING, MOVE_REFUSAL_UNSAFE_PATH,
        MOVE_SOURCE_SILENT, MOVE_STAYS_IGNORED, MOVE_STAYS_LARGE, MOVE_STAYS_SECRET,
        MOVE_THIS_COMPUTER, MOVE_UNFINISHED, MOVE_UNREACHABLE, MOVE_WARNING_BRANCH_IN_USE,
        MOVE_WARNING_EFFORT_NOT_OFFERED, MOVE_WARNING_FOLDER_SHARED, MOVE_WARNING_LFS_POINTERS,
        MOVE_WARNING_LFS_POINTERS_FROM, MOVE_WARNING_MODE_NOT_CARRIED,
        MOVE_WARNING_MODEL_NOT_OFFERED, MOVE_WARNING_WORKTREE_UNTRUSTED,
    },
};

/// `template` with each `{key}` replaced by its value in `fills`. A `{key}` that has no value is
/// left as it is. `MOVE_THIS_COMPUTER` stands for a name the client does not know: it is words and
/// not a name, so it takes a capital where it opens the sentence. A name is never changed.
pub fn fill(template: &str, fills: &[(&str, &str)]) -> String {
    fills
        .iter()
        .fold(template.to_owned(), |text, (key, value)| {
            let place = format!("{{{key}}}");
            let filled = text.replace(&place, value);
            if *value == MOVE_THIS_COMPUTER && text.starts_with(&place) {
                capitalized(&filled)
            } else {
                filled
            }
        })
}

/// `sentence` with its first letter in upper case.
fn capitalized(sentence: &str) -> String {
    let mut letters = sentence.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

/// What a sentence of a move names: the other computer, the source as this window calls it
/// (`MOVE_THIS_COMPUTER` when it does not know the name), and the agent's harness as the person
/// knows it. A computer's name is shown and never trusted (contract 22).
#[derive(Debug, Clone, Copy)]
pub struct Names<'a> {
    pub machine: &'a str,
    pub source: &'a str,
    pub harness: &'a str,
}

impl Default for Names<'_> {
    fn default() -> Self {
        Self {
            machine: "",
            source: MOVE_THIS_COMPUTER,
            harness: "",
        }
    }
}

/// What a refusal says, in words (section 7), with what it names filled in.
pub fn refusal(finding: &MoveFinding, names: Names<'_>) -> String {
    let template = match &finding.reason {
        MoveRefusal::EngineTooOld => MOVE_REFUSAL_ENGINE_TOO_OLD,
        MoveRefusal::RepositoryNotFound => MOVE_REFUSAL_REPOSITORY_NOT_FOUND,
        MoveRefusal::NoOrigin => MOVE_REFUSAL_NO_ORIGIN,
        MoveRefusal::BaseMissing => MOVE_REFUSAL_BASE_MISSING,
        MoveRefusal::HarnessNotInstalled => MOVE_REFUSAL_HARNESS_NOT_INSTALLED,
        MoveRefusal::HarnessNeedsLogin => MOVE_REFUSAL_HARNESS_NEEDS_LOGIN,
        MoveRefusal::FolderNotTrusted => MOVE_REFUSAL_FOLDER_NOT_TRUSTED,
        MoveRefusal::NoSpace => MOVE_REFUSAL_NO_SPACE,
        MoveRefusal::UnsafePath => MOVE_REFUSAL_UNSAFE_PATH,
        MoveRefusal::TooManyMoves => MOVE_REFUSAL_TOO_MANY_MOVES,
        MoveRefusal::NotAnAgentPane => MOVE_REFUSAL_NOT_AN_AGENT_PANE,
        MoveRefusal::NoRepository => MOVE_REFUSAL_NO_REPOSITORY,
        MoveRefusal::DetachedHead => MOVE_REFUSAL_DETACHED_HEAD,
        MoveRefusal::NoCommits => MOVE_REFUSAL_NO_COMMITS,
        MoveRefusal::GitBusy => MOVE_REFUSAL_GIT_BUSY,
        MoveRefusal::Conflicts => MOVE_REFUSAL_CONFLICTS,
        MoveRefusal::NestedRepository => MOVE_REFUSAL_NESTED_REPOSITORY,
        MoveRefusal::SubmoduleUnpushed => MOVE_REFUSAL_SUBMODULE_UNPUSHED,
        MoveRefusal::LfsUnpushed => MOVE_REFUSAL_LFS_UNPUSHED,
        MoveRefusal::TooLarge => MOVE_REFUSAL_TOO_LARGE,
        MoveRefusal::TurnRunning => MOVE_REFUSAL_TURN_RUNNING,
        MoveRefusal::OwnsTask => MOVE_REFUSAL_OWNS_TASK,
        MoveRefusal::HasHelpers => MOVE_REFUSAL_HAS_HELPERS,
        MoveRefusal::ChangedSincePrepare => MOVE_REFUSAL_CHANGED_SINCE_PREPARE,
        MoveRefusal::AlreadyMoving => MOVE_REFUSAL_ALREADY_MOVING,
        MoveRefusal::AlreadyMoved => MOVE_REFUSAL_ALREADY_MOVED,
        MoveRefusal::LeaseRunning => MOVE_REFUSAL_LEASE_RUNNING,
        MoveRefusal::CloneFailed => MOVE_REFUSAL_CLONE_FAILED,
        MoveRefusal::PushFailed => MOVE_REFUSAL_PUSH_FAILED,
        // A reason this build has never heard of (section 9.4).
        _ => MOVE_REFUSAL_OTHER,
    };
    let subject = finding.subject.as_deref().unwrap_or_default();
    let size = finding.size.as_deref().map(bytes_text).unwrap_or_default();
    let limit = finding.limit.as_deref().map(bytes_text).unwrap_or_default();
    fill(
        template,
        &[
            ("machine", names.machine),
            ("source", names.source),
            ("harness", names.harness),
            ("name", subject),
            ("folder", subject),
            ("operation", subject),
            ("size", &size),
            ("limit", &limit),
        ],
    )
}

/// What a warning of the target says (section 9.6).
pub fn warning(warning: &MoveWarning, names: Names<'_>) -> String {
    let template = match &warning.kind {
        MoveWarningKind::FolderShared => MOVE_WARNING_FOLDER_SHARED,
        MoveWarningKind::ModelNotOffered => MOVE_WARNING_MODEL_NOT_OFFERED,
        MoveWarningKind::EffortNotOffered => MOVE_WARNING_EFFORT_NOT_OFFERED,
        MoveWarningKind::ModeNotCarried => MOVE_WARNING_MODE_NOT_CARRIED,
        MoveWarningKind::WorktreeUntrusted => MOVE_WARNING_WORKTREE_UNTRUSTED,
        MoveWarningKind::BranchInUse => MOVE_WARNING_BRANCH_IN_USE,
        MoveWarningKind::LfsPointers if warning.subject.is_some() => MOVE_WARNING_LFS_POINTERS_FROM,
        MoveWarningKind::LfsPointers => MOVE_WARNING_LFS_POINTERS,
        _ => return String::new(),
    };
    let subject = warning.subject.as_deref().unwrap_or_default();
    let original = warning.original.as_deref().unwrap_or_default();
    fill(
        template,
        &[
            ("machine", names.machine),
            ("mode", subject),
            ("branch", subject),
            ("name", subject),
            ("original", original),
        ],
    )
}

/// A count of bytes as the person reads it; a number that is not one is not shown.
fn bytes_text(decimal: &str) -> String {
    decimal.parse::<usize>().map(file_size).unwrap_or_default()
}

/// The phase of a running move, in its words (section 10.2).
pub fn phase(phase: &MovePhase, machine: &str) -> String {
    let template = match phase {
        MovePhase::Stopping => MOVE_PROGRESS_STOPPING,
        MovePhase::Cloning => MOVE_PROGRESS_CLONING,
        MovePhase::Packing => MOVE_PROGRESS_PACKING,
        MovePhase::Sending => MOVE_PROGRESS_SENDING,
        MovePhase::Unpacking => MOVE_PROGRESS_UNPACKING,
        _ => MOVE_PROGRESS_STARTING,
    };
    fill(template, &[("machine", machine)])
}

/// What a running move says while `end` does not answer (section 8.3). Of the source it says that the
/// session has not moved only after a phase before the start: with no phase told, the carrier may be
/// reading a move that already left.
pub fn silent(end: End, phase: Option<&MovePhase>, names: Names<'_>) -> String {
    match (end, phase) {
        (
            End::Source,
            Some(
                MovePhase::Stopping
                | MovePhase::Cloning
                | MovePhase::Packing
                | MovePhase::Sending
                | MovePhase::Unpacking,
            ),
        ) => fill(MOVE_SOURCE_SILENT, &[("source", names.source)]),
        (End::Source, _) => fill(MOVE_UNREACHABLE, &[("machine", names.source)]),
        (End::Target, _) => fill(MOVE_UNREACHABLE, &[("machine", names.machine)]),
    }
}

/// What goes, under the chosen project (section 10.2): the changed and new files and their size,
/// and how the conversation continues.
pub fn what_goes(summary: &MoveSummary) -> Vec<String> {
    let size = file_size(
        usize::try_from(summary.estimated_bytes.parse::<u64>().unwrap_or(0)).unwrap_or(usize::MAX),
    );
    let memory = if summary.native_likely {
        MOVE_MEMORY_NATIVE.to_owned()
    } else {
        fill(
            MOVE_MEMORY_PACKAGE,
            &[(
                "count",
                &soyeht_protocol::limits::HARNESS_CONTINUATION_MESSAGES.to_string(),
            )],
        )
    };
    vec![
        fill(
            MOVE_FACTS,
            &[
                ("changed", &summary.changed_files.to_string()),
                ("new", &summary.new_files.to_string()),
                ("size", &size),
            ],
        ),
        memory,
    ]
}

/// What stays on this computer (section 5.4): the ignored files counted, the large and the
/// secret-looking ones named.
pub fn stays_behind(summary: &MoveSummary) -> Vec<String> {
    let left = &summary.left_behind;
    let mut lines = Vec::new();
    if left.ignored > 0 {
        lines.push(fill(
            MOVE_STAYS_IGNORED,
            &[("count", &left.ignored.to_string())],
        ));
    }
    push_listed(
        &mut lines,
        &left.large.names,
        left.large.count,
        MOVE_STAYS_LARGE,
        "large",
    );
    push_listed(
        &mut lines,
        &left.secret.names,
        left.secret.count,
        MOVE_STAYS_SECRET,
        "secret-looking",
    );
    lines
}

fn push_listed(lines: &mut Vec<String>, names: &[String], count: u32, line: &str, kind: &str) {
    lines.extend(names.iter().map(|name| fill(line, &[("name", name)])));
    let more = usize::try_from(count)
        .unwrap_or(usize::MAX)
        .saturating_sub(names.len());
    if more > 0 {
        let noun = if more == 1 { "file" } else { "files" };
        lines.push(format!("and {more} more {kind} {noun}"));
    }
}

/// "Sending 12 of 40 MB": the sent count in the unit of the total, with no unit of its own.
pub fn sending(done: u64, total: u64) -> String {
    let total_text = file_size(usize::try_from(total).unwrap_or(usize::MAX));
    let done_text = file_size(usize::try_from(done.min(total)).unwrap_or(usize::MAX));
    if done == 0 {
        return fill(
            MOVE_PROGRESS_SENDING,
            &[("done", "0"), ("total", &total_text)],
        );
    }
    let (number, unit) = total_text.split_once(' ').unwrap_or((&total_text, ""));
    let sent = done_text
        .split_once(' ')
        .filter(|(_, sent_unit)| *sent_unit == unit)
        .map_or(done_text.as_str(), |(sent_number, _)| sent_number);
    fill(
        MOVE_PROGRESS_SENDING,
        &[("done", sent), ("total", &format!("{number} {unit}"))],
    )
}

/// "Moved to {machine}, {time}" on the record, and "Moved to {machine}." where the time is not
/// known.
pub fn record(machine: &str, time: Option<&str>) -> String {
    match time {
        Some(time) => fill(MOVE_RECORD, &[("machine", machine), ("time", time)]),
        None => fill(MOVE_DONE, &[("machine", machine)]),
    }
}

/// "Moved here from {machine}, {time}": the marker of an arrival, without the time where it is not
/// known.
pub fn arrived(machine: &str, time: Option<&str>) -> String {
    match time {
        Some(time) => fill(MOVE_ARRIVED, &[("machine", machine), ("time", time)]),
        None => fill(MOVE_ARRIVED_NO_TIME, &[("machine", machine)]),
    }
}

/// "A move to {machine} didn't finish.": the banner of section 10.5. `machine` is the computer the
/// move goes to, on both sides of it.
pub fn unfinished(machine: &str) -> String {
    fill(MOVE_UNFINISHED, &[("machine", machine)])
}

/// How long before `now` something happened, as the record says it: "just now", "5m ago",
/// "1h 30m ago", "2d 1h ago" (the span is the usage detail's). Both are seconds since the epoch.
pub fn ago(at: f64, now: f64) -> String {
    let seconds = (now - at).max(0.0);
    if seconds < 60.0 {
        return MOVE_AGO_NOW.to_owned();
    }
    fill(MOVE_AGO, &[("duration", &duration_text(seconds as u64))])
}

#[cfg(test)]
mod overflow_tests;
#[cfg(test)]
mod tests;
