//! The terminal half of the new-pane surface: a new terminal runs a plain shell unless the person
//! picks a harness for it. Which harnesses are offered is the rule of
//! `contracts/vectors/new-pane-terminal.json`, which every client that offers them follows.

use crate::harness_picker::{self, Group};
use soyeht_protocol::{HarnessInfo, HarnessSource};

/// The harnesses a new terminal can run, in the order the pickers list them: the built-in ones
/// that are on this machine and ready. A custom entry is an ACP program with no terminal hooks,
/// and the engine refuses to start it in a terminal.
pub fn offered(harnesses: &[HarnessInfo]) -> Vec<&HarnessInfo> {
    harness_picker::layout(harnesses, "", None)
        .sections
        .into_iter()
        .filter(|(group, _)| *group == Group::Ready)
        .flat_map(|(_, ready)| ready)
        .filter(|harness| harness.available && harness.source != Some(HarnessSource::Custom))
        .collect()
}

#[cfg(test)]
mod tests;
