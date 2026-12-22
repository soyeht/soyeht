//! The folders of this machine, for a client that cannot show a folder dialog of its own: a window
//! showing another machine chooses a workspace's folder in this list (contract 22, section 7). It
//! answers with the names of folders only: it asks of each entry whether it is a folder, following
//! a link, opens no file and changes nothing. A client that may call it may already open a terminal
//! here, so it discloses nothing new to it; an agent's binding may not call it.
//!
//! A read the system holds back (a question on a Mac's screen, a share that is gone) keeps its
//! thread after its request was answered, so [`Reads`] bounds them: one at a time for a folder and
//! [`MOST_READS`] in all.

use crate::{
    core::Core,
    dispatch::Outcome,
    editor::project_error,
    errors::{self, Result},
    model,
    offload::Offload,
};
use serde_json::Value;
use soyeht_platform::fs::canonicalize;
use soyeht_protocol::{FolderListParams, FolderListResult, limits};
use std::{
    collections::BTreeSet,
    fs, io,
    path::{Component, Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

/// Longest one folder may take to be read. A disk or a network share may be slow, and on macOS the
/// read of a protected folder waits until the person answers the question on that Mac's screen.
/// The client waits this long and its margin, so it hears `folder_unanswered` rather than giving
/// up on the connection.
const LIST_TIMEOUT: Duration = Duration::from_secs(limits::FOLDER_LIST_TIMEOUT_SEC as u64);

/// Most folder reads that run at once, on time or not: the threads that folders nobody answers for
/// can hold, far fewer than the runtime's blocking threads.
const MOST_READS: usize = 8;

/// The folder reads that are still running.
#[derive(Clone, Default)]
pub(crate) struct Reads(Arc<Mutex<Running>>);

#[derive(Default)]
struct Running {
    count: usize,
    folders: BTreeSet<PathBuf>,
}

/// One read's place among [`Reads`], given back when the read ends.
struct Read {
    reads: Reads,
    /// The folder as the request wrote it, and as the system resolved it where that differs.
    folders: Vec<PathBuf>,
}

impl Reads {
    /// A place for a read that is about to start, before it asks the system anything.
    fn start(&self) -> Result<Read> {
        let mut running = self.running();
        if running.count >= MOST_READS {
            return Err(errors::folder_unanswered("Too many folders are being read"));
        }
        running.count += 1;
        Ok(Read {
            reads: self.clone(),
            folders: Vec::new(),
        })
    }

    fn running(&self) -> MutexGuard<'_, Running> {
        // Nothing runs while it is locked but the counting, so a poisoned lock holds a whole count.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Read {
    /// Takes `folder` for this read, unless another read of it is still running.
    fn of(&mut self, folder: &Path) -> Result<()> {
        if self.folders.iter().any(|held| held == folder) {
            return Ok(());
        }
        if !self.reads.running().folders.insert(folder.to_owned()) {
            return Err(errors::folder_unanswered("The folder is still being read"));
        }
        self.folders.push(folder.to_owned());
        Ok(())
    }
}

impl Drop for Read {
    fn drop(&mut self) {
        let mut running = self.reads.running();
        running.count -= 1;
        for folder in &self.folders {
            running.folders.remove(folder);
        }
    }
}

/// `folder.list`: one folder is read off the Core lock (ADR 0079).
pub(crate) fn request(core: &Core, params: &Value) -> Result<Outcome> {
    let request: FolderListParams = model::typed_params(params)?;
    let home = std::env::home_dir().filter(|home| home.is_absolute());
    let reads = core.background.folder_reads();
    Ok(Outcome::Offload(
        Offload::new(
            errors::folder_unanswered("The folder was not read in time"),
            LIST_TIMEOUT,
            move || {
                list(
                    &request,
                    home,
                    &reads,
                    soyeht_platform::fs::roots,
                    limits::PROJECT_TREE_ENTRIES,
                )
            },
            |_, listing| model::to_value(&listing?).map(Outcome::Reply),
        )
        .concurrent(),
    ))
}

/// The folders inside the one `request` names, `home` when it names none, at most `limit`; at a
/// root, the machine's `roots` too, where it has more than one.
fn list(
    request: &FolderListParams,
    home: Option<PathBuf>,
    reads: &Reads,
    roots: impl FnOnce() -> io::Result<Vec<PathBuf>>,
    limit: usize,
) -> Result<FolderListResult> {
    let from = match &request.path {
        Some(path) => PathBuf::from(path),
        None => home.ok_or_else(|| errors::not_found("This account has no home folder"))?,
    };
    if !from.is_absolute() {
        return Err(errors::invalid("A folder's path must be absolute"));
    }
    let from = match &request.name {
        Some(name) => from.join(plain_name(name)?),
        None => from,
    };
    let mut read = reads.start()?;
    // Resolving the path asks the system too, and may not come back either.
    read.of(&from)?;
    let folder = canonicalize(&from).map_err(project_error)?;
    read.of(&folder)?;
    let path = text(&folder)?;
    let mut folders = Vec::new();
    let mut truncated = false;
    for entry in fs::read_dir(&folder).map_err(project_error)? {
        let entry = entry.map_err(project_error)?;
        if !is_folder(&entry) {
            continue;
        }
        if let Ok(name) = entry.file_name().into_string() {
            folders.push(name);
        } else {
            // A name that is not text cannot be sent, and the list says it is not whole.
            truncated = true;
        }
    }
    folders.sort_by_cached_key(|name| (name.starts_with('.'), name.to_lowercase(), name.clone()));
    truncated |= folders.len() > limit;
    folders.truncate(limit);
    let parent = folder.parent().map(text).transpose()?;
    let roots = if parent.is_some() {
        None
    } else {
        let all = roots().map_err(project_error)?;
        let all = all
            .iter()
            .map(|root| text(root))
            .collect::<Result<Vec<_>>>()?;
        (all.len() > 1).then_some(all)
    };
    Ok(FolderListResult {
        path,
        parent,
        roots,
        folders,
        truncated,
    })
}

/// `name` as one entry of a folder: not empty, no separator, not `.` or `..`.
fn plain_name(name: &str) -> Result<&str> {
    let mut components = Path::new(name).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(only)), None) if only == name => Ok(name),
        _ => Err(errors::invalid("A folder's name must be one plain name")),
    }
}

/// A folder, or a link that leads to one. An entry that cannot be asked is left out.
fn is_folder(entry: &fs::DirEntry) -> bool {
    entry.file_type().is_ok_and(|kind| {
        if kind.is_symlink() {
            fs::metadata(entry.path()).is_ok_and(|target| target.is_dir())
        } else {
            kind.is_dir()
        }
    })
}

fn text(folder: &Path) -> Result<String> {
    folder
        .to_str()
        .map(str::to_owned)
        .ok_or_else(|| errors::invalid("This folder's path is not text"))
}

#[cfg(test)]
mod tests;
