//! Built-in adapters installed once from a lockfile, and run from there (ADR 0143, amended).
//!
//! `npx --yes <package>@<version>` pins the adapter's own version and nothing else: every package it
//! depends on is resolved from the registry at that moment, and its install scripts run. The
//! common adapters are instead installed once, with `npm ci` from a lockfile the engine carries,
//! which holds the exact version and the integrity hash of every package of the tree, and
//! with scripts off. A package whose bytes differ from the lock is refused by npm. A launch of the
//! pinned `npx` command is rewritten to `node <the installed entry>` where the start is sent, off
//! the Core lock, so a pane, the candidate of a harness switch and a sign-in terminal all run the
//! same installed tree (`user_cli::prepare`, which every send of an adapter goes through).
//!
//! The install takes minutes on a slow link, so a start that may install never holds one of the
//! shared background workers or the deadline of a request: it runs on a thread of its own
//! (`Core::start_process`, `Core::spawn_then_reply`). One install runs at a time per adapter, and
//! a failed one is remembered for a while, so the panes restored after an upgrade do not each
//! retry an install that cannot work (offline).
//!
//! Each start checks the installed tree again, cheaply (`place::tree_digest`): the entry script,
//! the adapter's manifest and npm's own record of the tree, against the digest taken when it was
//! installed. A tree that was changed afterwards is installed again.
//!
//! Anything else keeps its package runner. The lockfiles are `adapter_locks/<name>/`; a test ties
//! each to the package and version the registry snapshot pins, so a snapshot that moves on without
//! its lock fails the gate and does not silently go back to `npx`.

use super::{
    adapter_directory,
    package_runner::{PackageRunner, package_runner},
};
use crate::{
    errors::{self, Error, Result},
    streak::{Streak, first_failure, recovered},
};
use sha2::{Digest, Sha256};
use soyeht_platform::{fs::ensure_private_dir, log};
use soyeht_process::Limits;
use soyeht_ptyd::wire::Spawn;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

mod place;

/// The folder of the installed adapters, inside the adapters folder.
const INSTALLED: &str = "installed";
/// The file of an installed tree that names the lock it was installed from and the digest of the
/// tree as it was installed (`place::tree_digest`).
const MARKER: &str = ".soyeht-lock";
/// `npm ci` fetches the whole tree.
const INSTALL_TIMEOUT: Duration = Duration::from_secs(30 * 60);
const INSTALL_OUTPUT_BYTES: usize = 64 * 1024;
/// How long after a failed install the next start of the same adapter fails at once instead of
/// running `npm ci` again.
const FAILED_INSTALL_COOLDOWN: Duration = Duration::from_secs(60);
/// The characters of the lock digest that name the folder of a tree.
const FOLDER_DIGEST_CHARS: usize = 12;

/// An adapter the engine installs from a lockfile.
pub(crate) struct Locked {
    /// The registry package and its pinned version, as the snapshot's launch names them.
    pub(crate) package: &'static str,
    pub(crate) version: &'static str,
    /// The folder of the lockfiles, and of the installed tree.
    name: &'static str,
    /// The adapter's entry script, below `node_modules`.
    entry: &'static str,
    manifest: &'static str,
    lock: &'static str,
    /// Variables the engine gives the adapter's process, each with the one value the supervisor
    /// admits (`soyeht_ptyd::CODEX_PROMPT_SUGGESTIONS_OFF`): fixed here, never from a pane.
    pub(crate) environment: &'static [(&'static str, &'static str)],
}

pub(crate) const LOCKED: [Locked; 2] = [
    Locked {
        package: "@agentclientprotocol/claude-agent-acp",
        version: "0.100.0",
        name: "claude-agent-acp",
        entry: "@agentclientprotocol/claude-agent-acp/dist/index.js",
        manifest: include_str!("adapter_locks/claude-agent-acp/package.json"),
        lock: include_str!("adapter_locks/claude-agent-acp/package-lock.json"),
        environment: &[],
    },
    Locked {
        package: "@agentclientprotocol/codex-acp",
        version: "2.6.0",
        name: "codex-acp",
        entry: "@agentclientprotocol/codex-acp/dist/index.js",
        manifest: include_str!("adapter_locks/codex-acp/package.json"),
        lock: include_str!("adapter_locks/codex-acp/package-lock.json"),
        environment: &[soyeht_ptyd::CODEX_PROMPT_SUGGESTIONS_OFF],
    },
];

/// The failure to install, which repeats with each start.
static FAILURES: Mutex<Streak> = Mutex::new(Streak::once());
/// One install lock per adapter folder: starts of the same adapter wait for one install, while
/// different adapters install at the same time.
static INSTALLING: Mutex<InstallLocks> = Mutex::new(BTreeMap::new());
type InstallLocks = BTreeMap<PathBuf, Arc<Mutex<()>>>;
/// Held for the moment an install touches what the adapters share in `installed/`: the folders
/// moved aside, which one install sweeps while another may be making its own.
static PLACEMENT: Mutex<()> = Mutex::new(());
/// When the install of a folder last failed.
static FAILED_AT: Mutex<BTreeMap<PathBuf, Instant>> = Mutex::new(BTreeMap::new());

fn folder_lock(folder: &Path) -> Arc<Mutex<()>> {
    let mut locks = INSTALLING.lock().unwrap_or_else(PoisonError::into_inner);
    Arc::clone(
        locks
            .entry(folder.to_owned())
            .or_insert_with(|| Arc::new(Mutex::new(()))),
    )
}

impl Locked {
    /// The digest of the lock, which an installed tree carries to show what it was made from.
    fn digest(&self) -> String {
        let mut hash = Sha256::new();
        hash.update(self.manifest.as_bytes());
        hash.update([0]);
        hash.update(self.lock.as_bytes());
        format!("{:x}", hash.finalize())
    }

    /// The tree of this lock. Another lock of the same version is another folder, so a tree that
    /// an older engine's adapter may still run is never replaced in place.
    fn folder(&self, profile: &Path) -> PathBuf {
        adapter_directory::path(profile)
            .join(INSTALLED)
            .join(format!(
                "{}-{}-{}",
                self.name,
                self.version,
                &self.digest()[..FOLDER_DIGEST_CHARS]
            ))
    }

    fn entry_path(&self, folder: &Path) -> PathBuf {
        folder.join("node_modules").join(self.entry)
    }

    /// Whether `folder` holds a finished install of this lock that is still as it was made.
    fn installed(&self, folder: &Path) -> bool {
        let Ok(marker) = fs::read_to_string(folder.join(MARKER)) else {
            return false;
        };
        let Some((lock, tree)) = marker.split_once('\n') else {
            return false;
        };
        lock == self.digest() && place::tree_digest(self, folder).is_ok_and(|digest| digest == tree)
    }
}

/// The locked adapter `argv` launches, and the arguments after the package: exactly
/// `npx --yes <package>@<version> ...`.
fn locked_launch(argv: &[String]) -> Option<(&'static Locked, &[String])> {
    let (package, rest) = npx_package(argv)?;
    LOCKED
        .iter()
        .find(|locked| package == format!("{}@{}", locked.package, locked.version))
        .map(|locked| (locked, rest))
}

/// The package of `npx --yes <package> ...` and the arguments after it.
fn npx_package(argv: &[String]) -> Option<(&str, &[String])> {
    let [runner, yes, package, rest @ ..] = argv else {
        return None;
    };
    (package_runner(runner) == Some(PackageRunner::Npx) && yes == "--yes")
        .then_some((package.as_str(), rest))
}

/// The locked adapter `argv` would start through `npx` at a version the lock is not, and that
/// version: a launch saved under an older pin.
fn stale_locked_launch(argv: &[String]) -> Option<(&'static Locked, &str)> {
    let (package, _) = npx_package(argv)?;
    LOCKED.iter().find_map(|locked| {
        let version = package.strip_prefix(locked.package)?.strip_prefix('@')?;
        (version != locked.version).then_some((locked, version))
    })
}

/// The variables the engine gives the process of the locked adapter `argv` launches: none for any
/// other launch.
pub(crate) fn fixed_environment(argv: &[String]) -> &'static [(&'static str, &'static str)] {
    locked_launch(argv).map_or(&[], |(locked, _)| locked.environment)
}

fn argv_of(launch: &soyeht_protocol::HarnessLaunch) -> Vec<String> {
    std::iter::once(launch.command.clone())
        .chain(launch.args.iter().cloned())
        .collect()
}

/// Refuses the start of a built-in harness whose launch names a locked adapter at a version the
/// lock is not: the lock is the only way the engine starts a built-in adapter (ADR 0143), so a
/// launch saved under an older pin is refused, not run unlocked through `npx`. A custom entry is
/// its author's: it runs as written, whatever version it names.
pub(crate) fn refuse_stale_builtin(launch: &soyeht_protocol::HarnessLaunch) -> Result<()> {
    if !launch.id.starts_with(super::registry::BUILTIN_PREFIX) {
        return Ok(());
    }
    match stale_locked_launch(&argv_of(launch)) {
        Some((locked, version)) => Err(errors::stale_adapter(format!(
            "{}@{version} is not the version this Soyeht installs ({}). Restart Soyeht or switch \
             this pane's harness, and the pane starts {}@{}",
            locked.package, locked.version, locked.package, locked.version
        ))),
        None => Ok(()),
    }
}

/// Whether the start of `argv` may install an adapter first, which the code that sends it must
/// not do on a shared worker or within the deadline of a request.
pub(crate) fn is_locked_launch(argv: &[String]) -> bool {
    locked_launch(argv).is_some()
}

/// The package a built-in adapter downloads and runs, as `name@version` (`name==version` for
/// `uvx`), and whether the engine installs it from its lock. `None` for any launch that is not a
/// built-in adapter of a package runner. What a picker tells the person before the first start.
pub(crate) fn runner_package(launch: &soyeht_protocol::HarnessLaunch) -> Option<(String, bool)> {
    let runner = super::package_runner::builtin_package_runner(launch)?;
    let package = match runner {
        PackageRunner::Npx => launch.args.get(1),
        PackageRunner::Uvx => launch.args.first(),
    }?;
    Some((package.clone(), locked_launch(&argv_of(launch)).is_some()))
}

fn npm_program_in(directories: impl IntoIterator<Item = PathBuf>) -> PathBuf {
    super::registry::resolve_executable("npm", directories)
        .unwrap_or_else(|| PathBuf::from(if cfg!(windows) { "npm.cmd" } else { "npm" }))
}

fn npm_program() -> PathBuf {
    // Absolute entries only, as for every program the engine runs itself.
    let path = super::environment::launch_search_path();
    npm_program_in(std::env::split_paths(&path))
}

/// Turns npm's own error code in `stderr` into a fixed sentence for the person. Never includes
/// npm's text itself, which can hold paths.
fn install_failure_message(stderr: &str) -> &'static str {
    for line in stderr.lines() {
        let trimmed = line.trim();
        let code = trimmed
            .strip_prefix("npm error code ")
            .or_else(|| trimmed.strip_prefix("npm ERR! code "))
            .and_then(|rest| rest.split_whitespace().next());
        let Some(code) = code else {
            continue;
        };
        return match code {
            "ENOTFOUND" | "EAI_AGAIN" | "ECONNREFUSED" | "ECONNRESET" | "ETIMEDOUT"
            | "ENETUNREACH" | "EJSONPARSE" | "Z_DATA_ERROR" | "FETCH_ERROR" => {
                "The adapter's packages could not be installed because the package registry \
                 could not be reached. Check your network connection and try again."
            }
            code if matches!(code, "E407" | "UNABLE_TO_VERIFY_LEAF_SIGNATURE")
                || code.contains("CERT")
                || code.contains("SSL") =>
            {
                "The adapter's packages could not be installed because a proxy or TLS \
                 certificate was refused. Check your proxy or certificate settings and try again."
            }
            "ENOSPC" => {
                "The adapter's packages could not be installed because the disk is full. Free \
                 some space and try again."
            }
            "EINTEGRITY" => {
                "The adapter's packages could not be installed because a downloaded package did \
                 not match the engine's lock."
            }
            "EBADENGINE" => {
                "The adapter's packages could not be installed because this Node.js version is \
                 too old. Update Node.js and try again."
            }
            _ => continue,
        };
    }
    if stderr.to_ascii_lowercase().contains("unsupported engine") {
        return "The adapter's packages could not be installed because this Node.js version is \
                too old. Update Node.js and try again.";
    }
    "The adapter's packages could not be installed from the engine's lock"
}

/// Installs `locked` into `folder`: `npm ci` with scripts off, in a staging folder that holds only
/// the engine's own manifest and lock, then moved into place. Off the Core lock.
fn install(locked: &Locked, profile: &Path, folder: &Path, npm: &Path) -> Result<()> {
    let root = folder
        .parent()
        .ok_or_else(|| errors::internal("Adapter folder has no parent"))?;
    {
        let _placing = PLACEMENT.lock().unwrap_or_else(PoisonError::into_inner);
        ensure_private_dir(&adapter_directory::path(profile)).map_err(Error::from)?;
        ensure_private_dir(root).map_err(Error::from)?;
        place::sweep(root, locked.name);
    }
    let staging = root.join(format!(
        "{}{}-{}",
        place::STAGING,
        locked.name,
        uuid::Uuid::new_v4()
    ));
    ensure_private_dir(&staging).map_err(Error::from)?;
    let result = stage(locked, &staging, npm).and_then(|()| {
        let _placing = PLACEMENT.lock().unwrap_or_else(PoisonError::into_inner);
        place::replace(&staging, folder, root)
    });
    if result.is_err() {
        place::remove_tree(&staging);
    }
    result
}

fn stage(locked: &Locked, staging: &Path, npm: &Path) -> Result<()> {
    fs::write(staging.join("package.json"), locked.manifest)?;
    fs::write(staging.join("package-lock.json"), locked.lock)?;
    let mut command = Command::new(npm);
    command
        .args([
            "ci",
            "--ignore-scripts",
            "--no-audit",
            "--no-fund",
            "--loglevel=error",
        ])
        .current_dir(staging)
        .env("PATH", super::environment::launch_search_path());
    let output = soyeht_process::run(command, Limits::new(INSTALL_TIMEOUT, INSTALL_OUTPUT_BYTES))
        .map_err(run_error)?;
    if !output.success() {
        return Err(errors::harness_unavailable(install_failure_message(
            &output.stderr_text(),
        )));
    }
    // npm checked every package against the lock. The tree must also be the adapter asked for.
    let manifest = staging
        .join("node_modules")
        .join(locked.package)
        .join("package.json");
    let installed: serde_json::Value = serde_json::from_str(&fs::read_to_string(manifest)?)
        .map_err(|_| {
            errors::harness_unavailable("The installed adapter has no readable manifest")
        })?;
    let version = installed["version"].as_str();
    if version != Some(locked.version) || !locked.entry_path(staging).is_file() {
        return Err(errors::harness_unavailable(
            "The installed adapter is not the version the engine pins",
        ));
    }
    let tree = place::tree_digest(locked, staging)?;
    fs::write(staging.join(MARKER), format!("{}\n{tree}", locked.digest()))?;
    Ok(())
}

/// Turns a runner error from `npm ci` into a harness-unavailable error, with a plain sentence
/// for a timeout.
fn run_error(error: soyeht_process::Error) -> Error {
    if error.timed_out() {
        errors::harness_unavailable(
            "The adapter's packages could not be installed because the download took too long. \
             Check your network connection and try again.",
        )
    } else {
        errors::harness_unavailable(error.to_string())
    }
}

/// The error of an install that failed less than [`FAILED_INSTALL_COOLDOWN`] ago.
fn recent_failure(folder: &Path) -> Option<Error> {
    let failed = FAILED_AT.lock().unwrap_or_else(PoisonError::into_inner);
    failed
        .get(folder)
        .filter(|at| at.elapsed() < FAILED_INSTALL_COOLDOWN)
        .map(|_| {
            errors::harness_unavailable(
                "The adapter's packages could not be installed a moment ago; the next try is later",
            )
        })
}

fn remember_failure(folder: &Path, failed: bool) {
    let mut failures = FAILED_AT.lock().unwrap_or_else(PoisonError::into_inner);
    if failed {
        failures.insert(folder.to_owned(), Instant::now());
    } else {
        failures.remove(folder);
    }
}

/// Forgets a recent install failure for the locked adapter `launch` names, so a start a person
/// asked for tries at once instead of waiting out the cooldown.
pub(crate) fn forget_failure(profile: &Path, launch: &soyeht_protocol::HarnessLaunch) {
    if let Some((locked, _)) = locked_launch(&argv_of(launch)) {
        remember_failure(&locked.folder(profile), false);
    }
}

/// The installed entry of `locked`, installed first when it is not there or is not as it was
/// made. Starts that arrive while an install runs wait for it and use its tree; after a failure
/// they fail at once for a while.
fn ensure(locked: &Locked, profile: &Path, npm: Option<&Path>) -> Result<PathBuf> {
    let folder = locked.folder(profile);
    if locked.installed(&folder) {
        return Ok(locked.entry_path(&folder));
    }
    let lock = folder_lock(&folder);
    let _one_at_a_time = lock.lock().unwrap_or_else(PoisonError::into_inner);
    if locked.installed(&folder) {
        return Ok(locked.entry_path(&folder));
    }
    if let Some(error) = recent_failure(&folder) {
        return Err(error);
    }
    let resolved = npm.map_or_else(npm_program, Path::to_path_buf);
    match install(locked, profile, &folder, &resolved) {
        Ok(()) => {
            remember_failure(&folder, false);
            recovered(&FAILURES);
            Ok(locked.entry_path(&folder))
        }
        Err(error) => {
            remember_failure(&folder, true);
            if first_failure(&FAILURES, &log::Failure::failure_kind(&error)) {
                log::failure("engine.adapter_install_failed", &error);
            }
            Err(error)
        }
    }
}

/// `config` with the launch of a locked adapter replaced by the installed one: `node <entry>` and
/// the arguments after the package. Any other process is returned as it is. It runs `npm` the
/// first time, so it runs where the start is sent, off the Core lock.
pub(crate) fn installed_spawn(profile: &Path, config: Spawn) -> Result<Spawn> {
    installed_spawn_inner(profile, config, None)
}

#[cfg(test)]
fn installed_spawn_with(profile: &Path, config: Spawn, npm: &str) -> Result<Spawn> {
    installed_spawn_inner(profile, config, Some(Path::new(npm)))
}

fn installed_spawn_inner(profile: &Path, mut config: Spawn, npm: Option<&Path>) -> Result<Spawn> {
    let Some((locked, rest)) = locked_launch(&config.argv) else {
        return Ok(config);
    };
    let entry = ensure(locked, profile, npm)?;
    let entry = entry
        .to_str()
        .ok_or_else(|| errors::internal("Adapter path is not UTF-8"))?
        .to_owned();
    let mut argv = vec!["node".to_owned(), entry];
    argv.extend(rest.iter().cloned());
    config.argv = argv;
    Ok(config)
}

/// Holds installs, so a start that must install waits as it does behind a running `npm`.
#[cfg(test)]
pub(crate) fn hold_installs_for_test() -> std::sync::MutexGuard<'static, InstallLocks> {
    INSTALLING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Makes the installs of `LOCKED[index]` in `profile` fail at once, as just after a failed one.
#[cfg(test)]
pub(crate) fn fail_installs_for_test(profile: &Path, index: usize) {
    remember_failure(&LOCKED[index].folder(profile), true);
}

/// The launch of `LOCKED[index]` as the registry names it.
#[cfg(test)]
pub(crate) fn launch_argv_for_test(index: usize) -> Vec<String> {
    let locked = &LOCKED[index];
    vec![
        "npx".into(),
        "--yes".into(),
        format!("{}@{}", locked.package, locked.version),
        "--acp".into(),
    ]
}

/// A finished install of `LOCKED[index]` in `profile`, made with no `npm`: what a test of a start
/// needs, so that it installs nothing.
#[cfg(test)]
pub(super) fn seed_for_test(profile: &Path, index: usize) -> PathBuf {
    let locked = &LOCKED[index];
    let folder = locked.folder(profile);
    let package = folder.join("node_modules").join(locked.package);
    let entry = locked.entry_path(&folder);
    for (path, bytes) in [
        (
            package.join("package.json"),
            format!("{{\"version\":\"{}\"}}", locked.version),
        ),
        (entry, "// adapter".to_owned()),
    ] {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, bytes).unwrap();
    }
    let tree = place::tree_digest(locked, &folder).unwrap();
    fs::write(folder.join(MARKER), format!("{}\n{tree}", locked.digest())).unwrap();
    folder
}

#[cfg(test)]
mod tests;
