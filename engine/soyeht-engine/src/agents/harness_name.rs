//! The harness a chief names (contract 23). A model that opens a pane writes "codex" or
//! "Claude Code", not `registry.codex-acp`; the catalogue is the one place that knows what each
//! harness is called, so the name is matched against what the catalogue holds for it (its id, its
//! name and the label its panes carry) and no table of nicknames exists beside it.

use super::{
    naming::harness_label,
    registry::{self, BUILTIN_PREFIX},
};
use crate::{
    core::Core,
    errors::{self, Result},
};
use soyeht_protocol::HarnessLaunch;
use std::collections::BTreeSet;

/// Words a name may carry or lack: "Claude Code" and "Claude" are one harness, as "codex-acp"
/// and "Codex" are.
const GENERIC_WORDS: [&str; 4] = ["code", "cli", "agent", "acp"];

/// The longest part of a requested name an error repeats back.
const ECHOED_CHARS: usize = 64;

/// The ways `text` can be compared: its letters and digits joined, and the same without the
/// generic words at its end (unless that leaves nothing).
fn keys(text: &str) -> BTreeSet<String> {
    let mut words: Vec<String> = text
        .split(|character: char| !character.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect();
    let mut keys = BTreeSet::new();
    if words.is_empty() {
        return keys;
    }
    keys.insert(words.concat());
    while words.len() > 1
        && words
            .last()
            .is_some_and(|word| GENERIC_WORDS.contains(&word.as_str()))
    {
        words.pop();
    }
    keys.insert(words.concat());
    keys
}

fn keys_of(launch: &HarnessLaunch) -> BTreeSet<String> {
    let id = launch.id.strip_prefix(BUILTIN_PREFIX).unwrap_or(&launch.id);
    [id, launch.name.as_str(), harness_label(launch)]
        .into_iter()
        .flat_map(keys)
        .collect()
}

fn described(launches: &[HarnessLaunch]) -> String {
    launches
        .iter()
        .map(|launch| format!("{} ({})", launch.id, harness_label(launch)))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The id of the harness `requested` names among `launches`: an id as it is, else the one harness
/// whose id, name or label `requested` matches (when two match, the one that is `ready`, if only
/// one is: the catalogue holds the person's own entry beside the built-in one). A name that
/// matches none, or still more than one, is refused with the ids it could have meant, so the
/// caller corrects itself in one step.
fn pick(
    launches: &[HarnessLaunch],
    requested: &str,
    ready: impl Fn(&str) -> bool,
) -> Result<String> {
    if let Some(launch) = launches.iter().find(|launch| launch.id == requested) {
        return Ok(launch.id.clone());
    }
    let wanted = keys(requested);
    let mut matching: Vec<HarnessLaunch> = launches
        .iter()
        .filter(|launch| !keys_of(launch).is_disjoint(&wanted))
        .cloned()
        .collect();
    if matching.len() > 1 {
        let usable: Vec<HarnessLaunch> = matching
            .iter()
            .filter(|launch| ready(&launch.id))
            .cloned()
            .collect();
        if !usable.is_empty() {
            matching = usable;
        }
    }
    let echoed: String = requested.chars().take(ECHOED_CHARS).collect();
    match matching.as_slice() {
        [one] => Ok(one.id.clone()),
        [] => Err(errors::harness_unavailable(format!(
            "No harness is called \"{echoed}\". Use the id of one of: {}",
            described(launches)
        ))),
        several => Err(errors::harness_unavailable(format!(
            "\"{echoed}\" names more than one harness; use the id of one of: {}",
            described(several)
        ))),
    }
}

/// The id of the catalogue harness `requested` names (see [`pick`]).
pub(crate) fn resolve(core: &Core, requested: &str) -> Result<String> {
    let launches: Vec<HarnessLaunch> = registry::listed_entries(&core.directory)?
        .into_iter()
        .map(|entry| entry.launch)
        .collect();
    pick(&launches, requested, |id| {
        core.require_harness_ready(id).is_ok()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalogue() -> Vec<HarnessLaunch> {
        let directory =
            std::env::temp_dir().join(format!("soyeht-harness-name-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&directory).unwrap();
        let launches = registry::listed_entries(&directory)
            .unwrap()
            .into_iter()
            .map(|entry| entry.launch)
            .collect();
        std::fs::remove_dir_all(&directory).unwrap();
        launches
    }

    #[test]
    fn the_names_a_person_gives_a_harness_find_its_catalogue_id() {
        let launches = catalogue();
        for (requested, id) in [
            ("registry.codex-acp", "registry.codex-acp"),
            ("codex", "registry.codex-acp"),
            ("Codex", "registry.codex-acp"),
            ("Codex CLI", "registry.codex-acp"),
            ("codex-acp", "registry.codex-acp"),
            ("claude", "registry.claude-acp"),
            ("Claude Code", "registry.claude-acp"),
            ("claude-code", "registry.claude-acp"),
            ("Claude Agent", "registry.claude-acp"),
            ("opencode", "registry.opencode"),
            ("Open Code", "registry.opencode"),
            ("OpenCode", "registry.opencode"),
            ("cursor", "registry.cursor"),
            ("Cursor", "registry.cursor"),
        ] {
            assert_eq!(
                pick(&launches, requested, |_| false).unwrap(),
                id,
                "{requested}"
            );
        }
    }

    #[test]
    fn a_name_no_harness_has_is_refused_with_the_ids_to_choose_from() {
        let launches = catalogue();
        for requested in ["gpt", "", "code", "registry.nothing"] {
            let message = pick(&launches, requested, |_| false)
                .unwrap_err()
                .to_string();
            assert!(
                message.contains("registry.codex-acp"),
                "{requested}: {message}"
            );
            assert!(
                message.contains("registry.claude-acp"),
                "{requested}: {message}"
            );
        }
    }

    #[test]
    fn a_name_two_harnesses_share_is_refused_and_names_them() {
        let mut launches = catalogue();
        let mut twin = launches
            .iter()
            .find(|l| l.id == "registry.cursor")
            .unwrap()
            .clone();
        twin.id = "my-cursor".into();
        launches.push(twin);
        let message = pick(&launches, "cursor", |_| false)
            .unwrap_err()
            .to_string();
        assert!(
            message.contains("registry.cursor") && message.contains("my-cursor"),
            "{message}"
        );
        // The id is exact, so a harness with a twin is still reachable, and the ready twin wins a name.
        assert_eq!(
            pick(&launches, "my-cursor", |_| false).unwrap(),
            "my-cursor"
        );
        assert_eq!(
            pick(&launches, "cursor", |id| id == "my-cursor").unwrap(),
            "my-cursor"
        );
    }
}
