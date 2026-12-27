//! The harness a chief names (contract 23). A model that opens a pane writes "codex" or
//! "Claude Code", not `registry.codex-acp`; the catalogue is the one place that knows what each
//! harness is called, so the name is matched against what the catalogue holds for it (its id, its
//! name and the label its panes carry) and no table of nicknames exists beside it.

use super::{
    catalog::{self, SetupProbe},
    naming::harness_label,
    registry::{self, BUILTIN_PREFIX, PreparedHarness},
};
use crate::{
    core::Core,
    errors::{self, Result},
};
use soyeht_protocol::HarnessLaunch;
use std::{collections::BTreeSet, path::Path};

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

fn unknown_error(requested: &str, launches: &[HarnessLaunch]) -> errors::Error {
    let echoed: String = requested.chars().take(ECHOED_CHARS).collect();
    errors::harness_unavailable(format!(
        "No harness is called \"{echoed}\". Use the id of one of: {}",
        described(launches)
    ))
}

fn ambiguous_error(requested: &str, launches: &[HarnessLaunch]) -> errors::Error {
    let echoed: String = requested.chars().take(ECHOED_CHARS).collect();
    errors::harness_unavailable(format!(
        "\"{echoed}\" names more than one harness; use the id of one of: {}",
        described(launches)
    ))
}

fn matching_indices(launches: &[HarnessLaunch], requested: &str) -> Vec<usize> {
    if let Some(index) = launches.iter().position(|launch| launch.id == requested) {
        return vec![index];
    }
    let wanted = keys(requested);
    launches
        .iter()
        .enumerate()
        .filter(|(_, launch)| !keys_of(launch).is_disjoint(&wanted))
        .map(|(index, _)| index)
        .collect()
}

/// When more than one matches, those that are ready, if any is: the catalogue holds the person's own
/// entry beside the built-in one.
fn narrowed<T>(matching: Vec<T>, is_ready: impl Fn(&T) -> bool) -> Vec<T> {
    if matching.len() < 2 {
        return matching;
    }
    let (ready, others): (Vec<_>, Vec<_>) = matching.into_iter().partition(is_ready);
    if ready.is_empty() { others } else { ready }
}

/// One matching catalogue harness probed and (when its executable was found) prepared off the lock.
struct Candidate {
    probe: SetupProbe,
    prepared: Option<Result<PreparedHarness>>,
}

/// What looking up a requested harness name off the lock found, to be judged under the lock.
pub(crate) struct Lookup {
    requested: String,
    candidates: Vec<Candidate>,
}

/// Reads the catalogue off the lock, matches `requested` against it, and probes and prepares each
/// matching harness so the Core lock only judges setup state.
pub(crate) fn prepare(directory: &Path, requested: &str) -> Result<Lookup> {
    let entries = registry::listed_entries(directory)?;
    let launches: Vec<HarnessLaunch> = entries.iter().map(|entry| entry.launch.clone()).collect();
    let indices = matching_indices(&launches, requested);
    if indices.is_empty() {
        return Err(unknown_error(requested, &launches));
    }
    let candidates = indices
        .into_iter()
        .filter_map(|index| entries.get(index).cloned())
        .map(|entry| {
            let probe = catalog::probe_entry(entry.clone());
            let prepared = probe.is_resolved().then(|| registry::prepare_entry(entry));
            Candidate { probe, prepared }
        })
        .collect();
    Ok(Lookup {
        requested: requested.to_owned(),
        candidates,
    })
}

/// Chooses the harness from `lookup` under the lock and requires it to be ready: an exact id as
/// it is, else the one harness that matches (when two match, the one that is ready, if only one
/// is). Refuses an ambiguous or unready harness without touching the disk.
pub(crate) fn finish(core: &Core, lookup: Lookup) -> Result<(String, PreparedHarness)> {
    let is_ready = |candidate: &Candidate| core.require_setup_ready(&candidate.probe).is_ok();
    let candidates = narrowed(lookup.candidates, is_ready);
    if candidates.len() > 1 {
        let launches: Vec<HarnessLaunch> = candidates
            .iter()
            .map(|candidate| candidate.probe.launch().clone())
            .collect();
        return Err(ambiguous_error(&lookup.requested, &launches));
    }
    let Some(only) = candidates.into_iter().next() else {
        return Err(errors::harness_unavailable("Harness is not configured"));
    };
    core.require_setup_ready(&only.probe)?;
    let id = only.probe.launch().id.clone();
    let prepared = only
        .prepared
        .ok_or_else(|| errors::harness_unavailable("Harness executable is unavailable"))??;
    Ok((id, prepared))
}

/// What [`prepare`] and [`finish`] choose, for tests of the names alone.
#[cfg(test)]
fn pick(launches: &[HarnessLaunch], wanted: &str, ready: impl Fn(&str) -> bool) -> Result<String> {
    let matching = matching_indices(launches, wanted)
        .into_iter()
        .filter_map(|index| launches.get(index).cloned())
        .collect();
    match narrowed(matching, |launch: &HarnessLaunch| ready(&launch.id)).as_slice() {
        [one] => Ok(one.id.clone()),
        [] => Err(unknown_error(wanted, launches)),
        several => Err(ambiguous_error(wanted, several)),
    }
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
