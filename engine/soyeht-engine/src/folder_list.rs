//! The folders of this machine, for a client that cannot show a folder dialog of its own: a window
//! showing another machine chooses a workspace's folder in this list (contract 22, section 7). It
//! reads names and nothing else, and changes nothing. A client that may call it may already open a
//! terminal here, so it discloses nothing new to it; an agent's binding may not call it.

use crate::{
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
    fs,
    path::{Component, Path, PathBuf},
    time::Duration,
};

/// Longest one folder may take to be read, on a disk or a network share that is slow to answer.
const LIST_TIMEOUT: Duration = Duration::from_secs(30);

/// `folder.list`: one folder is read off the Core lock (ADR 0079).
pub(crate) fn request(params: &Value) -> Result<Outcome> {
    let request: FolderListParams = model::typed_params(params)?;
    Ok(Outcome::Offload(
        Offload::new(
            "Folder listing timed out",
            LIST_TIMEOUT,
            move || list(&request, std::env::home_dir(), limits::PROJECT_TREE_ENTRIES),
            |_, listing| model::to_value(&listing?).map(Outcome::Reply),
        )
        .concurrent(),
    ))
}

/// The folders inside the one `request` names, `home` when it names none, at most `limit`.
fn list(
    request: &FolderListParams,
    home: Option<PathBuf>,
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
    let folder = canonicalize(&from).map_err(project_error)?;
    let path = text(&folder)?;
    let mut folders = Vec::new();
    let mut truncated = false;
    for entry in fs::read_dir(&folder).map_err(project_error)? {
        let entry = entry.map_err(project_error)?;
        if !is_folder(&entry) {
            continue;
        }
        match entry.file_name().into_string() {
            Ok(name) => folders.push(name),
            // A name that is not text cannot be sent, and the list says it is not whole.
            Err(_) => truncated = true,
        }
    }
    folders.sort_by_cached_key(|name| (name.starts_with('.'), name.to_lowercase(), name.clone()));
    truncated |= folders.len() > limit;
    folders.truncate(limit);
    Ok(FolderListResult {
        path,
        parent: folder.parent().map(text).transpose()?,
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
    match entry.file_type() {
        Ok(kind) if kind.is_symlink() => {
            fs::metadata(entry.path()).is_ok_and(|target| target.is_dir())
        }
        Ok(kind) => kind.is_dir(),
        Err(_) => false,
    }
}

fn text(folder: &Path) -> Result<String> {
    folder
        .to_str()
        .map(str::to_owned)
        .ok_or_else(|| errors::invalid("This folder's path is not text"))
}

#[cfg(test)]
mod tests;
