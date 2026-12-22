//! What the target believes of a manifest: nothing it can check itself (contract 26, section 9.2).
//!
//! A manifest is what a stranger wrote. Its sizes, counts and hashes are read against the limits
//! before one part is accepted, and a name that could reach outside the project is refused
//! here, at `move.receive`, with nothing held. What git alone can prove (that the head is in the
//! bundle, that no path collides) waits for `move.materialize`.

use super::refused_by_target;
use crate::errors::{self, Result};
use soyeht_protocol::{
    MoveArtifact, MoveArtifactKind, MoveLeftBehind, MoveManifest, MoveRefusal, limits,
};
use soyeht_vcs::carry::{is_move_id, is_object_id};
use std::path::{Component, Path};

/// The longest text of a manifest that is not a name of the limits above (an origin, a key).
pub(super) const MAX_TEXT_BYTES: usize = 2048;
/// The longest branch git itself accepts, so a longer name cannot be a branch.
pub(super) const BRANCH_BYTES: usize = 255;

/// Refuses a manifest that cannot be what the source's engine made, or that is over a limit.
pub(super) fn check(manifest: &MoveManifest, move_id: &str) -> Result<()> {
    if !is_move_id(&manifest.move_id) || manifest.move_id != move_id {
        return Err(errors::invalid("The manifest is for another move"));
    }
    if !is_object_id(&manifest.head) {
        return Err(errors::invalid("The head of a move is a full object name"));
    }
    plain(&manifest.branch, BRANCH_BYTES, "The branch of a move")?;
    for text in [&manifest.repo_key, &manifest.origin, &manifest.source_name] {
        plain(text, MAX_TEXT_BYTES, "A text of the manifest")?;
    }
    plain(&manifest.pane.name, MAX_TEXT_BYTES, "The name of the pane")?;
    for text in [
        &manifest.harness_version,
        &manifest.harness_fingerprint,
        &Some(manifest.at.clone()),
    ]
    .into_iter()
    .flatten()
    {
        plain(text, MAX_TEXT_BYTES, "A text of the manifest")?;
    }
    if let Some(subfolder) = &manifest.subfolder {
        subfolder_of(subfolder)?;
    }
    left_behind(&manifest.left_behind)?;
    artifacts(&manifest.artifacts)
}

/// A text with no control character and no longer than `limit` bytes.
pub(super) fn plain(text: &str, limit: usize, what: &str) -> Result<()> {
    if text.is_empty() || text.len() > limit || text.chars().any(char::is_control) {
        return Err(errors::invalid(format!(
            "{what} is text of at most {limit} bytes with no control character"
        )));
    }
    Ok(())
}

/// The pane's place under the repository: a relative path of plain components, so that the
/// target never joins it to a folder and lands outside it.
fn subfolder_of(subfolder: &str) -> Result<()> {
    plain(subfolder, MAX_TEXT_BYTES, "The subfolder of a move")?;
    let plain_components = Path::new(subfolder)
        .components()
        .all(|component| matches!(component, Component::Normal(_)));
    if !plain_components || subfolder.contains('\\') {
        return Err(refused_by_target(
            MoveRefusal::UnsafePath,
            "The subfolder is not a path under the project",
        ));
    }
    Ok(())
}

fn left_behind(left: &MoveLeftBehind) -> Result<()> {
    for list in [&left.large, &left.secret] {
        if list.names.len() > limits::MOVE_LISTED_FILES
            || list
                .names
                .iter()
                .any(|name| name.len() > limits::MOVE_LISTED_NAME_BYTES)
        {
            return Err(errors::invalid("A list of left-behind files is too long"));
        }
    }
    Ok(())
}

/// The most bytes of one artifact (contract 26, section 8.4).
fn cap(kind: &MoveArtifactKind) -> u64 {
    let bytes = match kind {
        MoveArtifactKind::Git => limits::MOVE_GIT_BYTES,
        MoveArtifactKind::Native => limits::MOVE_NATIVE_BYTES,
        _ => limits::MOVE_TRANSCRIPT_BYTES,
    };
    bytes as u64
}

fn is_hash(text: &str) -> bool {
    text.len() == 64 && text.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f'))
}

/// How many parts `bytes` make: every part is `movePartBytes` but the last.
pub(super) fn parts_of(bytes: u64) -> u64 {
    bytes.div_ceil(limits::MOVE_PART_BYTES as u64)
}

/// The bytes of part `index` of an artifact of `bytes`.
pub(super) fn part_size(bytes: u64, index: u32) -> u64 {
    let part = limits::MOVE_PART_BYTES as u64;
    bytes.saturating_sub(u64::from(index) * part).min(part)
}

/// The size an artifact says it has.
pub(super) fn bytes_of(artifact: &MoveArtifact) -> Result<u64> {
    // The one way to write a number, so that two spellings of a size are never two sizes.
    match artifact.bytes.parse::<u64>() {
        Ok(bytes) if bytes.to_string() == artifact.bytes => Ok(bytes),
        _ => Err(errors::invalid(
            "The size of an artifact is a number of bytes",
        )),
    }
}

fn artifacts(artifacts: &[MoveArtifact]) -> Result<()> {
    let mut total = 0u64;
    let mut seen = Vec::new();
    for artifact in artifacts {
        if !matches!(
            artifact.kind,
            MoveArtifactKind::Git | MoveArtifactKind::Transcript | MoveArtifactKind::Native
        ) || seen.contains(&artifact.kind)
        {
            return Err(errors::invalid("An artifact is unknown or listed twice"));
        }
        seen.push(artifact.kind.clone());
        let bytes = bytes_of(artifact)?;
        let parts = parts_of(bytes);
        if bytes == 0
            || parts != u64::from(artifact.parts)
            || parts != artifact.part_hashes.len() as u64
            || !is_hash(&artifact.sha256)
            || !artifact.part_hashes.iter().all(|hash| is_hash(hash))
        {
            return Err(errors::invalid(
                "The parts of an artifact do not describe its bytes",
            ));
        }
        if parts > limits::MOVE_PARTS as u64 || bytes > cap(&artifact.kind) {
            return Err(refused_by_target(
                MoveRefusal::TooLarge,
                "An artifact is over its limit",
            ));
        }
        total = total.saturating_add(bytes);
    }
    if !seen.contains(&MoveArtifactKind::Transcript) {
        return Err(errors::invalid("A move carries a transcript"));
    }
    if total > limits::MOVE_BYTES as u64 {
        return Err(refused_by_target(
            MoveRefusal::TooLarge,
            "The artifacts together are over the limit",
        ));
    }
    Ok(())
}

/// The bytes of every artifact together, which the target needs room for twice (section 7.1).
pub(super) fn total_bytes(manifest: &MoveManifest) -> u64 {
    manifest
        .artifacts
        .iter()
        .map(|artifact| artifact.bytes.parse::<u64>().unwrap_or(0))
        .sum()
}
