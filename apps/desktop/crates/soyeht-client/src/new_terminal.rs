//! The terminal half of the new-pane surface: a new terminal runs a plain shell unless the person
//! picks a harness for it. Which harnesses are offered, and what happens to a chosen one that
//! stops being offered, is the rule of `contracts/vectors/new-pane-terminal.json`, which every
//! client that offers them follows.

use crate::harness_picker::{self, Group};
use soyeht_protocol::HarnessInfo;

/// Why a terminal is not created.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blocker {
    NoFolder,
    TerminalHarnessUnavailable,
}

/// One harness of the list a new terminal is picked from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub id: String,
    pub title: String,
    /// Whether picking it starts a terminal.
    pub ready: bool,
}

/// The harnesses a new terminal can run, in the order the pickers list them: the ready ones that
/// the engine says a terminal pane can start. An engine that does not say is offered none.
pub fn offered(harnesses: &[HarnessInfo]) -> Vec<&HarnessInfo> {
    harness_picker::layout(harnesses, "", None)
        .sections
        .into_iter()
        .filter(|(group, _)| *group == Group::Ready)
        .flat_map(|(_, ready)| ready)
        .filter(|harness| harness.available && harness.starts_in_terminal == Some(true))
        .collect()
}

/// What stops a terminal in `directory` from being created with `chosen`, empty for a plain
/// shell. A chosen harness that is no longer offered stops it: no plain shell replaces it.
pub fn blocker(harnesses: &[HarnessInfo], directory: &str, chosen: &str) -> Option<Blocker> {
    if directory.is_empty() {
        return Some(Blocker::NoFolder);
    }
    let offered = chosen.is_empty() || offered(harnesses).iter().any(|h| h.id == chosen);
    (!offered).then_some(Blocker::TerminalHarnessUnavailable)
}

/// The rows of an open list: what is offered now, then each harness of `listed` (what the list
/// showed when it was opened) that no longer is, which stays and says it is not ready.
pub fn choices(harnesses: &[HarnessInfo], listed: &[String]) -> Vec<Choice> {
    let ready = offered(harnesses);
    let gone = harnesses.iter().filter(|harness| {
        listed.contains(&harness.id) && !ready.iter().any(|other| other.id == harness.id)
    });
    ready
        .iter()
        .map(|harness| Choice {
            id: harness.id.clone(),
            title: harness.name.clone(),
            ready: true,
        })
        .chain(gone.map(|harness| Choice {
            id: harness.id.clone(),
            title: format!("{} (not ready)", harness.name),
            ready: false,
        }))
        .collect()
}

#[cfg(test)]
mod tests;
