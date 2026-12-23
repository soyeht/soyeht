//! The version of a harness installed with npm (contract 05, "The version"). Its path carries none:
//! the manifest of its package says it, in the folder where the harness's install layout ends. That
//! is not always the nearest manifest: a harness that ships one package for each system runs a file
//! of that package, inside its own.
//!
//! The path is what the foreground process is, so a program in a pane chooses it, and the manifest
//! with it. What is read is a label: it is held to the shape of a version, and nothing may be typed,
//! answered or approved for a version alone.

use super::harnesses::Known;
use crate::npm_manifest;
use soyeht_platform::{fs::canonicalize, process::inspect::MAX_ARGUMENT_BYTES};
use soyeht_ptyd::wire::MAX_FOREGROUND;
use std::{
    borrow::Cow,
    collections::VecDeque,
    io,
    path::Path,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

/// How a layout that is an npm package starts.
const PACKAGES: &str = "node_modules/";

/// How many processes are remembered: one for each terminal a scan may ask about, so that a scan
/// never pushes out what it needs itself.
const REMEMBERED: usize = MAX_FOREGROUND;

/// The longest a version is, as the contract says (`TerminalHarness.version`).
const LONGEST_VERSION: usize = 64;

/// A process of a harness that may be a file of an npm package.
pub(super) struct Packaged {
    known: &'static Known,
    pid: u32,
    file: String,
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
            known,
            pid,
            file: file.to_owned(),
            is_link,
        })
    }

    /// Reads the version. The files are the machine's, so this never runs under the Core lock.
    fn version(&self) -> io::Result<Option<String>> {
        let file = if self.is_link {
            let led = canonicalize(Path::new(&self.file))?;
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

/// A process whose manifest was read, and what it said.
struct Read {
    instance_id: String,
    pid: u32,
    file: String,
    version: Option<String>,
}

/// The versions read from manifests, by process: a pane that prints all day is scanned all day, and
/// its harness's manifest is read once. The least recently seen process is forgotten first. This is
/// the engine's memory, so after a restart of the engine a manifest is read once more.
#[derive(Clone, Default)]
pub(super) struct Versions(Arc<Mutex<VecDeque<Read>>>);

impl Versions {
    /// The version of the harness that `packaged` is, in the terminal process `instance_id`. A
    /// manifest that cannot be read, or says no version, gives none, and is not tried again for
    /// that process.
    pub(super) fn of(&self, instance_id: &str, packaged: &Packaged) -> Option<String> {
        if let Some(version) = self.remembered(instance_id, packaged) {
            return version;
        }
        let version = match packaged.version() {
            Ok(version) => {
                npm_manifest::was_read();
                version
            }
            Err(error) => {
                npm_manifest::unread(&error);
                None
            }
        };
        let mut read = self.lock();
        if read.len() >= REMEMBERED {
            read.pop_front();
        }
        read.push_back(Read {
            instance_id: instance_id.to_owned(),
            pid: packaged.pid,
            file: packaged.file.clone(),
            version: version.clone(),
        });
        version
    }

    fn remembered(&self, instance_id: &str, packaged: &Packaged) -> Option<Option<String>> {
        let mut read = self.lock();
        let at = read.iter().position(|read| {
            read.pid == packaged.pid
                && read.instance_id == instance_id
                && read.file == packaged.file
        })?;
        let found = read.remove(at)?;
        let version = found.version.clone();
        read.push_back(found);
        Some(version)
    }

    /// Held for the list alone, never while a file is read.
    fn lock(&self) -> MutexGuard<'_, VecDeque<Read>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests;
