use super::digest::executable_digest;
use crate::errors::{self, Result};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use soyeht_platform::fs::{OpenOptionsPrivateExt, WriteMode, stage_replacement};
use soyeht_protocol::{HarnessEnvironmentVariable, HarnessLaunch, HarnessSource, limits};
use std::{
    collections::BTreeSet,
    fs::{self, OpenOptions},
    io::Read,
    path::{Component, Path, PathBuf},
};

pub(super) const BUILTIN_PREFIX: &str = "registry.";
const BUILTIN_SNAPSHOT: &str = include_str!("acp_registry_snapshot.json");
const BUILTIN_AGENT_COUNT: usize = 41;
const SOURCE_DIGEST: &str = "2e0ddd7be13f676b48158f266ba8d64a29da7c80e971b493664ed993dd99e295";
const SNAPSHOT_DIGEST: &str = "0e2f35d99afcc2fbdd37fbab4c5fbbf7bb44061cbd29553308a4be81e99a5613";

/// Whether a built-in harness has been checked against the real program (ADR 0143). The
/// catalogue lists an `Experimental` one nowhere, so no new pane starts on it; a pane already bound
/// to it still resolves it, because every lookup by id reads the whole catalogue.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Support {
    Supported,
    Experimental,
}

#[derive(Clone)]
pub(crate) struct RegistryEntry {
    pub launch: HarnessLaunch,
    pub source: HarnessSource,
    /// A custom entry is the person's own choice and is always supported.
    pub support: Support,
    recipe_directories: Vec<PathBuf>,
    local_commands: Vec<String>,
    /// What a terminal sign-in method's arguments follow: the command's own subcommand, when the
    /// method (`agy`'s `--login`) is an argument of it and not of the program (ADR 0192).
    pub(crate) terminal_auth_prefix: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Snapshot {
    source: String,
    source_version: String,
    source_sha256: String,
    agents: Vec<SnapshotEntry>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SnapshotEntry {
    id: String,
    name: String,
    version: String,
    support: Support,
    command: String,
    args: Vec<String>,
    #[serde(default)]
    environment: Vec<HarnessEnvironmentVariable>,
    #[serde(default)]
    user_directories: Vec<String>,
    #[serde(default)]
    local_commands: Vec<String>,
    #[serde(default)]
    terminal_auth_prefix: Vec<String>,
}

fn valid_environment(environment: &[HarnessEnvironmentVariable]) -> bool {
    let mut keys = BTreeSet::new();
    environment.len() <= 32
        && environment.iter().all(|item| {
            !item.key.is_empty()
                && item.key.len() <= 128
                && item
                    .key
                    .chars()
                    .all(|character| character == '_' || character.is_ascii_alphanumeric())
                && !item.value.contains('\0')
                && item.value.len() <= 4096
                && keys.insert(item.key.clone())
        })
}

fn valid_custom_environment(environment: &[HarnessEnvironmentVariable]) -> bool {
    valid_environment(environment)
        && environment.iter().all(|item| {
            !matches!(item.key.as_str(), "PATH" | "HOME" | "USER" | "LOGNAME")
                && !item.key.starts_with("SOYEHT_")
        })
}

fn direct_custom_command(command: &str) -> bool {
    let path = Path::new(command);
    let direct = path.is_absolute() || path.components().count() == 1;
    let blocked_wrapper = path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| {
            matches!(
                name,
                "env" | "sh" | "bash" | "dash" | "fish" | "ksh" | "zsh"
            )
        });
    direct && !blocked_wrapper
}

fn valid_launch(entry: &HarnessLaunch) -> bool {
    !entry.id.is_empty()
        && entry.id.chars().count() <= 128
        && !entry.name.is_empty()
        && entry.name.chars().count() <= 256
        && !entry.command.is_empty()
        && entry.command.len() <= 4096
        && !entry.command.contains('\0')
        && entry.version.len() <= 128
        && entry.args.len() <= 64
        && entry
            .args
            .iter()
            .all(|argument| argument.len() <= 4096 && !argument.contains('\0'))
        && entry.environment.as_deref().is_none_or(valid_environment)
}

fn valid_custom_launch(entry: &HarnessLaunch) -> bool {
    !entry.id.starts_with(BUILTIN_PREFIX)
        && valid_launch(entry)
        && direct_custom_command(&entry.command)
        && entry
            .environment
            .as_deref()
            .is_none_or(valid_custom_environment)
}

pub(super) fn pinned_package(value: &str) -> bool {
    !value.starts_with('-')
        && (value.rsplit_once('@').is_some_and(|(name, version)| {
            !name.is_empty() && !version.is_empty() && version != "latest"
        }) || value
            .rsplit_once("==")
            .is_some_and(|(name, version)| !name.is_empty() && !version.is_empty()))
}

fn valid_builtin_runner(entry: &HarnessLaunch) -> bool {
    match entry.command.as_str() {
        "npx" => {
            entry.args.first().is_some_and(|value| value == "--yes")
                && entry.args.get(1).is_some_and(|value| pinned_package(value))
        }
        "uvx" => entry
            .args
            .first()
            .is_some_and(|value| pinned_package(value)),
        _ => Path::new(&entry.command).components().count() == 1,
    }
}

pub(crate) fn builtin_entries() -> Result<Vec<RegistryEntry>> {
    if format!("{:x}", Sha256::digest(BUILTIN_SNAPSHOT.as_bytes())) != SNAPSHOT_DIGEST {
        return Err(errors::internal("Embedded ACP registry bytes changed"));
    }
    let snapshot: Snapshot = serde_json::from_str(BUILTIN_SNAPSHOT)
        .map_err(|_| errors::internal("Embedded ACP registry is invalid"))?;
    if snapshot.source != "https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json"
        || snapshot.source_version != "1.0.0"
        || snapshot.source_sha256 != SOURCE_DIGEST
        || snapshot.agents.len() != BUILTIN_AGENT_COUNT
    {
        return Err(errors::internal("Embedded ACP registry identity changed"));
    }
    let home = std::env::home_dir();
    let mut seen = BTreeSet::new();
    snapshot
        .agents
        .into_iter()
        .map(|entry| {
            let directories_valid = entry.user_directories.len() <= 8
                && entry.user_directories.iter().all(|directory| {
                    !directory.is_empty()
                        && Path::new(directory)
                            .components()
                            .all(|component| matches!(component, Component::Normal(_)))
                });
            let local_commands_valid = entry.local_commands.len() <= 8
                && entry.local_commands.iter().all(|command| {
                    !command.is_empty()
                        && command.len() <= 128
                        && Path::new(command).components().count() == 1
                });
            let terminal_auth_prefix_valid = entry.terminal_auth_prefix.len() <= 8
                && entry.terminal_auth_prefix.iter().all(|argument| {
                    !argument.is_empty() && argument.len() <= 128 && !argument.contains('\0')
                });
            let directories = entry
                .user_directories
                .iter()
                .filter_map(|directory| {
                    let relative = Path::new(directory);
                    home.as_ref()
                        .filter(|_| !relative.is_absolute())
                        .map(|home| home.join(relative))
                })
                .collect::<Vec<_>>();
            let launch = HarnessLaunch {
                id: entry.id,
                name: entry.name,
                command: entry.command,
                args: entry.args,
                version: entry.version,
                environment: (!entry.environment.is_empty()).then_some(entry.environment),
            };
            if !launch.id.starts_with(BUILTIN_PREFIX)
                || !seen.insert(launch.id.clone())
                || !valid_launch(&launch)
                || !valid_builtin_runner(&launch)
                || !directories_valid
                || !local_commands_valid
                || !terminal_auth_prefix_valid
            {
                return Err(errors::internal("Embedded ACP registry entry is invalid"));
            }
            Ok(RegistryEntry {
                launch,
                source: HarnessSource::BuiltIn,
                support: entry.support,
                recipe_directories: directories,
                local_commands: entry.local_commands,
                terminal_auth_prefix: entry.terminal_auth_prefix,
            })
        })
        .collect()
}

/// This file belongs to the local profile. Remote pane creation can select an
/// entry by ID but cannot supply a command or change this launch configuration.
fn custom_bytes(directory: &Path) -> Result<Option<Vec<u8>>> {
    let path = directory.join("harnesses.json");
    let metadata = match fs::symlink_metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(errors::io(error)),
    };
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(errors::invalid("Harness registry must be a regular file"));
    }
    let file = OpenOptions::new()
        .read(true)
        .open_no_follow(&path)
        .map_err(errors::io)?;
    if !file.metadata().map_err(errors::io)?.is_file() {
        return Err(errors::invalid("Harness registry must be a regular file"));
    }
    let mut bytes = Vec::new();
    file.take(limits::JSON_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(errors::io)?;
    if bytes.len() > limits::JSON_BYTES {
        return Err(errors::invalid("Harness registry exceeds 1 MiB"));
    }
    Ok(Some(bytes))
}

fn parse_custom_entries(bytes: Option<&[u8]>) -> Result<Vec<HarnessLaunch>> {
    let Some(bytes) = bytes else {
        return Ok(Vec::new());
    };
    let entries: Vec<HarnessLaunch> =
        serde_json::from_slice(bytes).map_err(|_| errors::invalid("Invalid harness registry"))?;
    let mut seen = BTreeSet::new();
    if entries.len() > 64
        || entries
            .iter()
            .any(|entry| !seen.insert(entry.id.clone()) || !valid_custom_launch(entry))
    {
        return Err(errors::invalid("Invalid or duplicate harness launch entry"));
    }
    Ok(entries)
}

pub(crate) fn custom_launches(directory: &Path) -> Result<Vec<HarnessLaunch>> {
    let bytes = custom_bytes(directory)?;
    parse_custom_entries(bytes.as_deref())
}

fn custom_entries(directory: &Path) -> Result<Vec<RegistryEntry>> {
    let entries = custom_launches(directory)?;
    Ok(entries
        .into_iter()
        .map(|launch| RegistryEntry {
            launch,
            source: HarnessSource::Custom,
            support: Support::Supported,
            recipe_directories: Vec::new(),
            local_commands: Vec::new(),
            terminal_auth_prefix: Vec::new(),
        })
        .collect())
}

fn encoded_custom_entries(entries: &[HarnessLaunch]) -> Result<Vec<u8>> {
    let mut bytes = serde_json::to_vec_pretty(entries)
        .map_err(|_| errors::internal("Harness registry serialization failed"))?;
    bytes.push(b'\n');
    if bytes.len() > limits::JSON_BYTES {
        return Err(errors::invalid("Harness registry exceeds 1 MiB"));
    }
    Ok(bytes)
}

fn registry_unchanged(directory: &Path, expected: Option<&[u8]>) -> Result<bool> {
    Ok(custom_bytes(directory)?.as_deref() == expected)
}

fn write_custom_entries(
    directory: &Path,
    expected: Option<&[u8]>,
    entries: &[HarnessLaunch],
) -> Result<()> {
    let bytes = encoded_custom_entries(entries)?;
    let staged = stage_replacement(
        &directory.join("harnesses.json"),
        &bytes,
        WriteMode::OwnerOnly,
    )
    .map_err(errors::io)?;
    if !registry_unchanged(directory, expected)? {
        // Dropping the staged file removes it.
        return Err(errors::stale_version(
            "Harness registry changed while it was being edited",
        ));
    }
    staged.commit().map_err(errors::io)?;
    Ok(())
}

pub(crate) fn create_custom(directory: &Path, launch: HarnessLaunch) -> Result<HarnessLaunch> {
    if !valid_custom_launch(&launch) {
        return Err(errors::invalid("Invalid custom harness launch entry"));
    }
    let prior = custom_bytes(directory)?;
    let mut entries = parse_custom_entries(prior.as_deref())?;
    if let Some(existing) = entries.iter().find(|entry| entry.id == launch.id) {
        return if existing == &launch {
            Ok(existing.clone())
        } else {
            Err(errors::idempotency_conflict(
                "Custom harness identifier is already in use",
            ))
        };
    }
    entries.push(launch.clone());
    write_custom_entries(directory, prior.as_deref(), &entries)?;
    Ok(launch)
}

pub(crate) fn update_custom(directory: &Path, launch: HarnessLaunch) -> Result<HarnessLaunch> {
    if !valid_custom_launch(&launch) {
        return Err(errors::invalid("Invalid custom harness launch entry"));
    }
    let prior = custom_bytes(directory)?;
    let mut entries = parse_custom_entries(prior.as_deref())?;
    let existing = entries
        .iter_mut()
        .find(|entry| entry.id == launch.id)
        .ok_or_else(|| errors::not_found("Custom harness not found"))?;
    if existing == &launch {
        return Ok(launch);
    }
    *existing = launch.clone();
    write_custom_entries(directory, prior.as_deref(), &entries)?;
    Ok(launch)
}

pub(crate) fn remove_custom(directory: &Path, id: &str) -> Result<bool> {
    if id.is_empty() || id.chars().count() > 128 || id.starts_with(BUILTIN_PREFIX) {
        return Err(errors::invalid("Invalid custom harness identifier"));
    }
    let prior = custom_bytes(directory)?;
    let mut entries = parse_custom_entries(prior.as_deref())?;
    let count = entries.len();
    entries.retain(|entry| entry.id != id);
    if entries.len() == count {
        return Ok(false);
    }
    write_custom_entries(directory, prior.as_deref(), &entries)?;
    Ok(true)
}

pub(crate) fn catalogue_entries(directory: &Path) -> Result<Vec<RegistryEntry>> {
    let mut entries = custom_entries(directory)?;
    entries.extend(builtin_entries()?);
    Ok(entries)
}

/// The entries a new pane may start on: what `harness.list` shows.
pub(crate) fn listed_entries(directory: &Path) -> Result<Vec<RegistryEntry>> {
    let mut entries = catalogue_entries(directory)?;
    entries.retain(|entry| entry.support == Support::Supported);
    Ok(entries)
}

pub fn entries(directory: &Path) -> Result<Vec<HarnessLaunch>> {
    Ok(catalogue_entries(directory)?
        .into_iter()
        .map(|entry| entry.launch)
        .collect())
}

/// A program found on a search path: the file as the path names it, and the file it resolves to.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Found {
    /// The directory's entry, which stays valid when an update replaces the file it links to.
    pub entry: PathBuf,
    /// The canonical path (`soyeht_platform::fs::canonicalize`), which names one version.
    pub canonical: PathBuf,
}

pub(crate) fn find_executable(
    command: &str,
    directories: impl IntoIterator<Item = PathBuf>,
) -> Option<Found> {
    let path = Path::new(command);
    let candidates = if path.is_absolute() {
        vec![path.to_owned()]
    } else if path.components().count() == 1 {
        directories
            .into_iter()
            .flat_map(|directory| executable_names(command).map(move |name| directory.join(name)))
            .collect()
    } else {
        vec![]
    };
    candidates
        .into_iter()
        .filter_map(|entry| {
            // ignored: a search-path entry that does not exist is not a candidate
            let canonical = soyeht_platform::fs::canonicalize(&entry).ok()?;
            Some(Found { entry, canonical })
        })
        .find(|found| is_executable(&found.canonical))
}

/// Returns the search-path entry (made absolute) rather than its canonical target, so multi-call
/// shims (Volta, mise, snap) see the name they were invoked by and `package_runner` recognises it.
pub(crate) fn resolve_executable(
    command: &str,
    directories: impl IntoIterator<Item = PathBuf>,
) -> Option<PathBuf> {
    let entry = find_executable(command, directories)?.entry;
    if entry.is_absolute() {
        Some(entry)
    } else {
        // ignored: a relative search-path entry cannot be made absolute without a current directory
        std::path::absolute(&entry).ok()
    }
}

/// The file names a command can have in a directory: as typed on Unix, and with the extensions
/// Windows runs when none is typed.
#[cfg(unix)]
fn executable_names(command: &str) -> impl Iterator<Item = String> {
    std::iter::once(command.to_owned())
}

#[cfg(windows)]
const WINDOWS_EXTENSIONS: [&str; 4] = ["exe", "cmd", "bat", "com"];

#[cfg(windows)]
fn has_windows_extension(path: &Path) -> bool {
    path.extension().is_some_and(|extension| {
        WINDOWS_EXTENSIONS
            .iter()
            .any(|known| extension.eq_ignore_ascii_case(known))
    })
}

#[cfg(windows)]
fn executable_names(command: &str) -> impl Iterator<Item = String> {
    let typed = has_windows_extension(Path::new(command));
    std::iter::once(command.to_owned()).chain(
        WINDOWS_EXTENSIONS
            .into_iter()
            .filter(move |_| !typed)
            .map(move |extension| format!("{command}.{extension}")),
    )
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// Windows runs a file by its extension, not by a permission bit.
#[cfg(windows)]
fn is_executable(path: &Path) -> bool {
    path.is_file() && has_windows_extension(path)
}

pub fn executable(command: &str) -> Option<PathBuf> {
    resolve_executable(command, super::environment::candidate_directories(&[]))
}

pub(crate) fn resolve_entry(mut entry: RegistryEntry) -> Option<HarnessLaunch> {
    let path = resolve_executable(
        &entry.launch.command,
        super::environment::candidate_directories(&entry.recipe_directories),
    )?;
    entry.launch.command = path.to_str()?.into();
    Some(entry.launch)
}

// A registry package runner is locally owned only after a companion command is
// found or an ACP session previously opened. The runner alone is launchable,
// but its package remains unverified until the user explicitly starts it.
pub(crate) fn locally_installed(entry: &RegistryEntry, previous_success: bool) -> bool {
    if matches!(entry.source, HarnessSource::Custom)
        || super::package_runner::package_runner(&entry.launch.command).is_none()
    {
        return resolve_entry(entry.clone()).is_some();
    }
    if previous_success {
        return resolve_entry(entry.clone()).is_some();
    }
    let directories = super::environment::candidate_directories(&entry.recipe_directories);
    entry
        .local_commands
        .iter()
        .any(|command| resolve_executable(command, directories.clone()).is_some())
}

/// A harness whose program was found and read: what a pane starts with, and the SHA-256 of the
/// program, which tells its builds apart. Only [`prepare_entry`] makes one, so the two are always of
/// one reading, and code that needs both cannot be given a digest from anywhere else.
#[derive(Clone, Debug, PartialEq)]
pub struct PreparedHarness {
    launch: HarnessLaunch,
    digest: String,
}

impl PreparedHarness {
    /// The launch and the digest of the harness `id`. One prepared for another harness, because what
    /// the request names changed meanwhile, starts nothing.
    pub(crate) fn of(self, id: &str) -> Result<(HarnessLaunch, String)> {
        self.launch(id)?;
        Ok(self.into_parts())
    }

    /// What [`Self::of`] gives, only looked at.
    pub(crate) fn launch(&self, id: &str) -> Result<&HarnessLaunch> {
        if self.launch.id == id {
            Ok(&self.launch)
        } else {
            Err(errors::harness_unavailable(
                "Harness changed while it was being started",
            ))
        }
    }

    pub(crate) fn into_parts(self) -> (HarnessLaunch, String) {
        (self.launch, self.digest)
    }
}

/// Reads the whole program, so it must run off the Core lock.
pub(crate) fn prepare_entry(entry: RegistryEntry) -> Result<PreparedHarness> {
    let launch = resolve_entry(entry)
        .ok_or_else(|| errors::harness_unavailable("Harness executable is unavailable"))?;
    let digest = executable_digest(Path::new(&launch.command))?;
    Ok(PreparedHarness { launch, digest })
}

fn configured_entry(directory: &Path, id: &str) -> Result<RegistryEntry> {
    catalogue_entries(directory)?
        .into_iter()
        .find(|entry| entry.launch.id == id)
        .ok_or_else(|| errors::harness_unavailable("Harness is not configured in this profile"))
}

/// The launch the catalogue names for a harness, as written: not resolved to a program on this
/// machine, so it holds when the harness cannot be started now.
pub(crate) fn catalogue_launch(directory: &Path, id: &str) -> Result<HarnessLaunch> {
    Ok(configured_entry(directory, id)?.launch)
}

/// The launch a harness would start with, without reading its executable.
pub(crate) fn resolve(directory: &Path, id: &str) -> Result<HarnessLaunch> {
    resolve_entry(configured_entry(directory, id)?)
        .ok_or_else(|| errors::harness_unavailable("Harness executable is unavailable"))
}

pub fn prepare(directory: &Path, id: &str) -> Result<PreparedHarness> {
    prepare_entry(configured_entry(directory, id)?)
}

pub(crate) fn prepare_local_terminal(
    directory: &Path,
    id: &str,
) -> Result<(HarnessLaunch, PathBuf)> {
    let entry = configured_entry(directory, id)?;
    let command = terminal_program(&entry).ok_or_else(|| {
        errors::harness_unavailable("Harness has no local terminal command available")
    })?;
    Ok((entry.launch, command))
}

/// The program a terminal pane runs for `entry`, when this machine has it. A package runner is
/// not one: a terminal runs the harness's own program, never a package it downloads.
pub(crate) fn terminal_program(entry: &RegistryEntry) -> Option<PathBuf> {
    let directories = super::environment::candidate_directories(&entry.recipe_directories);
    // An entry that is the program itself (`opencode acp`) runs as that program in a terminal.
    let own_program = [entry.launch.command.clone()];
    let programs = if entry.local_commands.is_empty()
        && super::package_runner::package_runner(&entry.launch.command).is_none()
        && entry.source != HarnessSource::Custom
    {
        &own_program[..]
    } else {
        &entry.local_commands[..]
    };
    programs
        .iter()
        .find_map(|command| resolve_executable(command, directories.clone()))
}

#[cfg(test)]
pub(super) mod tests;

#[cfg(all(test, windows))]
mod windows_tests {
    use super::*;

    #[test]
    fn dotted_command_gets_windows_extensions_while_known_extensions_stay_as_typed() {
        let python: Vec<String> = executable_names("python3.12").collect();
        assert_eq!(
            python,
            [
                "python3.12",
                "python3.12.exe",
                "python3.12.cmd",
                "python3.12.bat",
                "python3.12.com",
            ]
        );
        for typed in ["claude.exe", "npm.CMD", "tool.Bat", "edit.com"] {
            assert_eq!(executable_names(typed).collect::<Vec<_>>(), [typed]);
        }
    }
}
