//! The version of a harness installed with npm (contract 05, "The version"). Its path carries none:
//! the manifest of its package says it, in the folder where the harness's install layout ends. That
//! is not always the nearest manifest: a harness that ships one package for each system runs a file
//! of that package, inside its own.
//!
//! The path is what the foreground process is, so a program in a pane chooses it, and the manifest
//! with it. What is read is a label: it is held to the shape of a version, and nothing may be typed,
//! answered or approved for a version alone.

use super::harnesses::Known;
use crate::{core::Core, errors::Result, npm_manifest};
use soyeht_platform::{fs::canonicalize, process::inspect::MAX_ARGUMENT_BYTES};
use soyeht_protocol::TerminalHarness;
use std::{
    borrow::Cow,
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

/// How a layout that is an npm package starts.
const PACKAGES: &str = "node_modules/";

/// The longest a version is, as the contract says (`TerminalHarness.version`).
const LONGEST_VERSION: usize = 64;

/// A program of a harness that may be a file of an npm package.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Packaged {
    pid: u32,
    file: String,
    known: &'static Known,
    /// The file is the link npm made in a folder of the `PATH`, as it was invoked: it leads to the
    /// package and holds no layout itself.
    is_link: bool,
}

/// `path` cut where `layout` ends in it: up to its last folder, and what follows.
pub(super) fn split_at_layout<'a>(path: &'a str, layout: &str) -> Option<(&'a str, &'a str)> {
    let mut parts = Vec::new();
    let mut start = 0;
    for part in path.split(['/', '\\']) {
        if !part.is_empty() {
            parts.push((start, part));
        }
        start += part.len() + 1;
    }
    let wanted: Vec<&str> = layout.split('/').collect();
    let found = parts.windows(wanted.len()).find(|window| {
        let mut pairs = window.iter().zip(&wanted);
        pairs.all(|((_, part), want)| part.to_lowercase() == **want)
    })?;
    let (start, last) = found.last()?;
    Some(path.split_at(start + last.len()))
}

/// Whether `part` reads as a version: three numbers joined by dots, and an optional suffix.
pub(super) fn is_version(part: &str) -> bool {
    let Some(number) = part.split(['-', '+']).next() else {
        return false;
    };
    let numbers: Vec<&str> = number.split('.').collect();
    numbers.len() == 3
        && numbers
            .iter()
            .all(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
        && part.len() <= LONGEST_VERSION
        && part
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+' | '_'))
}

/// The folder of the package that `path` is a file of, and the layout that ends in it.
fn package_of<'a>(known: &'static Known, path: &'a str) -> Option<(&'a str, &'static str)> {
    let mut layouts = known.layouts.iter();
    layouts.find_map(|layout| {
        let (folder, file) = layout
            .starts_with(PACKAGES)
            .then(|| split_at_layout(path, layout))??;
        (!file.is_empty()).then_some((folder, *layout))
    })
}

/// A file of the harness's own package when `program` is the script npm writes on Windows in place
/// of a link: the packages are in the folder it is in.
fn beside_its_shim(known: &Known, program: &Path) -> Option<PathBuf> {
    let shim = program.extension()?.eq_ignore_ascii_case("cmd");
    let folder = shim.then(|| program.parent())??;
    let layouts = known.layouts.iter();
    layouts
        .filter(|layout| layout.starts_with(PACKAGES))
        .map(|layout| folder.join(layout).join("package.json"))
        .find(|manifest| manifest.is_file())
}

/// The ending of the layout of a package made for one system (`-linux-x64`), after the layout of
/// the harness's own package. The version of such a package ends the same way.
fn system_ending(known: &Known, layout: &'static str) -> Option<&'static str> {
    known
        .layouts
        .iter()
        .filter_map(|own| layout.strip_prefix(own))
        .find(|ending| ending.starts_with('-'))
}

impl Packaged {
    /// The process `pid` that runs `file`, or `None` when no manifest can say its version. `script`
    /// tells that an interpreter runs the file, which can then be a link. A relative path leads
    /// nowhere, since the folder the process works in is not known, and one that was cut short is
    /// not the link's.
    pub(super) fn of(known: &'static Known, pid: u32, file: &str, script: bool) -> Option<Self> {
        let npm = known.layouts.iter().any(|own| own.starts_with(PACKAGES));
        if !npm || !Path::new(file).is_absolute() {
            return None;
        }
        let is_link = package_of(known, file).is_none();
        (!is_link || (script && file.len() < MAX_ARGUMENT_BYTES)).then(|| Self {
            pid,
            file: file.to_owned(),
            known,
            is_link,
        })
    }

    /// The version, or none when the manifest cannot be read or does not say one, which is logged.
    pub(super) fn told(&self) -> Option<String> {
        match self.version() {
            Ok(version) => {
                npm_manifest::was_read();
                version
            }
            Err(error) => {
                npm_manifest::unread(&error);
                None
            }
        }
    }

    /// Reads the version. The files are the machine's, so this never runs under the Core lock.
    fn version(&self) -> io::Result<Option<String>> {
        let file = if self.is_link {
            let led = canonicalize(Path::new(&self.file))?;
            let led = beside_its_shim(self.known, &led).unwrap_or(led);
            Cow::Owned(led.to_string_lossy().into_owned())
        } else {
            Cow::Borrowed(self.file.as_str())
        };
        // A link that leads elsewhere is a script of another install: it has no version to read.
        let Some((folder, layout)) = package_of(self.known, &file) else {
            return Ok(None);
        };
        let manifest = npm_manifest::read(Path::new(folder))?;
        let version = manifest.version.as_deref().map(|version| {
            system_ending(self.known, layout)
                .and_then(|ending| version.strip_suffix(ending))
                .unwrap_or(version)
        });
        let version = version.filter(|version| is_version(version));
        match version {
            Some(version) => Ok(Some(version.to_owned())),
            None => Err(io::ErrorKind::InvalidData.into()),
        }
    }
}

/// A process of a terminal whose version only a manifest says.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Process {
    instance_id: String,
    packaged: Packaged,
}

impl Process {
    pub(super) fn new(instance_id: &str, packaged: Packaged) -> Self {
        Self {
            instance_id: instance_id.to_owned(),
            packaged,
        }
    }
}

/// The version that the manifest of each pane's harness says. It is remembered, so that a pane that
/// prints all day, and is scanned all day, has it read once.
#[derive(Default)]
pub(super) struct Versions(BTreeMap<String, Latest>);

/// The last process of a pane whose version only a manifest says.
struct Latest {
    process: Process,
    /// It is what the last read of the pane found in front, not a process the person put aside.
    in_front: bool,
    was_read: bool,
    /// What was read. None, once it was read, is a manifest that gave no version.
    version: Option<String>,
}

impl Versions {
    /// Takes in what is in front of the pane, and says its version when that was read before.
    pub(super) fn seen(&mut self, pane_id: &str, process: Option<Process>) -> Option<String> {
        let latest = self.0.get_mut(pane_id);
        let Some(process) = process else {
            if let Some(latest) = latest {
                latest.in_front = false;
            }
            return None;
        };
        if let Some(latest) = latest.filter(|latest| latest.process == process) {
            latest.in_front = true;
            return latest.version.clone();
        }
        let latest = Latest {
            process,
            in_front: true,
            was_read: false,
            version: None,
        };
        self.0.insert(pane_id.to_owned(), latest);
        None
    }

    /// The process in front of the pane, when its manifest is still to be read.
    pub(super) fn unread(&self, pane_id: &str) -> Option<&Process> {
        let latest = self.0.get(pane_id)?;
        (latest.in_front && !latest.was_read).then_some(&latest.process)
    }

    /// Takes in what the manifest of `process` said. Whether the process is in front of the pane.
    fn read(&mut self, pane_id: &str, process: &Process, version: Option<String>) -> bool {
        let latest = self.0.get_mut(pane_id);
        let Some(latest) = latest.filter(|latest| latest.process == *process) else {
            return false;
        };
        latest.was_read = true;
        latest.version = version;
        latest.in_front
    }

    pub(super) fn forget(&mut self, pane_id: &str) {
        self.0.remove(pane_id);
    }
}

/// The job that reads the manifest for a pane.
pub(super) fn job(pane_id: &str) -> String {
    format!("terminal.harness-version:{pane_id}")
}

/// Reads the manifest of the harness in front of the pane, if it was not read. The path is one a
/// program in the pane chose, and its disk may never answer. So nothing waits for the read: it
/// has a thread of its own, and a pane has one at a time.
pub(super) fn read_version(core: &mut Core, pane_id: &str) {
    let job = job(pane_id);
    if !core.background.accepts(&job) {
        return;
    }
    let Some(process) = core.foreground().versions.unread(pane_id).cloned() else {
        return;
    };
    core.background.run_alone(&job);
    let hooks = Arc::clone(&core.hooks);
    let packaged = process.packaged.clone();
    let pane_id = pane_id.to_owned();
    core.spawn_prompt_background(
        job,
        move || {
            hooks.before_manifest_read();
            Ok(packaged.told())
        },
        move |core, told| finish_version(core, &pane_id, &process, told),
        |_| true,
    )
    // A job that cannot start logs it under its own name, and says nothing of the scan. The
    // next scan tries again.
    .unwrap_or_default();
}

/// Takes in what a manifest said, and shows it if its process is still in front of the pane.
fn finish_version(
    core: &mut Core,
    pane_id: &str,
    process: &Process,
    told: Result<Option<String>>,
) -> Result<()> {
    // Work that failed is not tried again for the process.
    let (version, ended) = match told {
        Ok(version) => (version, Ok(())),
        Err(error) => (None, Err(error)),
    };
    let versions = &mut core.foreground_mut().versions;
    if versions.read(pane_id, process, version.clone()) {
        show_version(core, pane_id, process, version)?;
    } else if versions.unread(pane_id).is_some() {
        // Another process came in front while this one was read: the next scan has it read.
        core.foreground_mut().note_output(pane_id);
    }
    ended
}

fn show_version(
    core: &mut Core,
    pane_id: &str,
    process: &Process,
    version: Option<String>,
) -> Result<()> {
    // A pane whose process ended since the last scan has no harness to show it of.
    let stored = core.panes.get(pane_id).map(|running| &running.stored);
    let harness = stored
        .filter(|stored| !stored.closed)
        .filter(|stored| stored.instance_id.as_ref() == Some(&process.instance_id))
        .and_then(|stored| stored.pane.terminal_harness.clone());
    match harness {
        Some(harness) => {
            core.set_terminal_harness(pane_id, Some(TerminalHarness { version, ..harness }))
        }
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests;
