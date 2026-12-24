//! The terminal half of the new-pane surface: a new terminal runs a plain shell unless the person
//! picks a harness for it. Which harnesses are offered, and what happens to a chosen one that
//! stops being offered, is the rule of `contracts/vectors/new-pane-terminal.json`, which every
//! client that offers them follows.

use crate::{harness_picker, new_agent};
use soyeht_protocol::HarnessInfo;

/// Why a terminal is not created.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blocker {
    NoFolder,
    TerminalHarnessUnavailable,
}

impl Blocker {
    /// What to tell the person.
    pub fn explanation(self) -> &'static str {
        match self {
            Self::NoFolder => new_agent::Blocker::NoFolder.explanation(),
            Self::TerminalHarnessUnavailable => {
                "This harness cannot start in a terminal on that computer. Choose another or a plain \
                 shell."
            }
        }
    }
}

/// A harness as a list showed it when the person opened it, which names its row if the engine
/// stops listing it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub id: String,
    pub name: String,
}

/// One harness of the list a new terminal is picked from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub id: String,
    pub title: String,
    /// Why picking it starts nothing; `None` when it starts a terminal.
    pub blocker: Option<Blocker>,
}

impl Choice {
    fn ready(harness: &HarnessInfo) -> Self {
        Self {
            id: harness.id.clone(),
            title: harness.name.clone(),
            blocker: None,
        }
    }
}

/// The harnesses a new terminal can run, in the agent picker's order: the ones the engine says a
/// terminal pane can start. The state of a harness's agent adapter does not count, since a
/// terminal runs the harness's own program and is where the person signs in. An engine that does
/// not say is offered none.
pub fn offered(harnesses: &[HarnessInfo]) -> Vec<&HarnessInfo> {
    harness_picker::grouped(harnesses, "", None)
        .into_iter()
        .flat_map(|(_, group)| group)
        .filter(|harness| harness.starts_in_terminal == Some(true))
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

/// What a list that is opened now shows.
pub fn listed(harnesses: &[HarnessInfo]) -> Vec<Listed> {
    offered(harnesses)
        .into_iter()
        .map(|harness| Listed {
            id: harness.id.clone(),
            name: harness.name.clone(),
        })
        .collect()
}

/// The rows of a list: each harness of `listed` (what it showed when it was opened) in its place,
/// which says it is unavailable once it is no longer offered, whether or not the engine still
/// lists it; then what has been offered since. A folded list has no `listed`.
pub fn choices(harnesses: &[HarnessInfo], listed: &[Listed]) -> Vec<Choice> {
    let offered = offered(harnesses);
    let before =
        listed.iter().map(
            |entry| match offered.iter().find(|harness| harness.id == entry.id) {
                Some(harness) => Choice::ready(harness),
                None => Choice {
                    id: entry.id.clone(),
                    title: format!("{} (unavailable)", entry.name),
                    blocker: Some(Blocker::TerminalHarnessUnavailable),
                },
            },
        );
    let since = offered
        .iter()
        .filter(|harness| !listed.iter().any(|entry| entry.id == harness.id))
        .map(|harness| Choice::ready(harness));
    before.chain(since).collect()
}

#[cfg(test)]
mod tests;
