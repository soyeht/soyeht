//! The rule for the search path of the engine's git: one probe, built in one place (ADR 0135).

use super::{engine_root, shipped_sources_of};
use std::fs;

/// The files that may name `Probe::system`, the probe of the engine process's own `PATH`, which
/// for an engine started at login is not the person's: `soyeht-platform` defines it, and
/// `git_probe` of the engine builds the one probe every git of the engine takes from it (ADR 0135).
const PROCESS_PROBE_FILES: &[&str] = &[
    "soyeht-engine/src/agents/environment.rs",
    "soyeht-platform/src/git.rs",
];

#[test]
fn the_search_path_of_the_engines_git_is_decided_in_one_place() {
    let crates = fs::read_dir(engine_root())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|folder| folder.join("src").is_dir());
    let named = shipped_sources_of(crates)
        .into_iter()
        .filter(|(file, source)| {
            !PROCESS_PROBE_FILES.contains(&file.as_str()) && source.contains("Probe::system")
        })
        .map(|(file, _)| file)
        .collect::<Vec<_>>();
    assert!(
        named.is_empty(),
        "take the engine's probe (`agents::environment::git_probe`), not the process's: {named:?}"
    );
}
