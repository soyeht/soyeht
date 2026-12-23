//! `project.tree.list` and `project.tree.watch`: the lazy project panel tree.
//!
//! A client lists one folder at a time as the person expands it, then names
//! the folders it shows. The engine follows those folders from file events
//! (`project_watch.rs`) and tells only that connection when one changes, so
//! the panel follows files created, renamed or deleted by agents, terminals or
//! other apps.

use super::{persistence::parameters, project_paths::ProjectRoot, project_watch::prepare_watch};
use crate::{
    core::Core,
    errors::{self, Result},
    model,
};
use crate::{dispatch::Outcome, offload::Offload};
use serde_json::Value;
use soyeht_protocol::{
    ProjectTreeListParams, ProjectTreeListResult, ProjectTreeWatchParams, ProjectTreeWatchResult,
    limits::{PROJECT_TREE_ENTRIES, PROJECT_TREE_WATCHES},
    method,
};
use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

/// Longest a watch may take to start and list its folders before the request fails.
const WATCH_TIMEOUT: Duration = Duration::from_secs(30);
/// Longest the listing of one folder may take before the request fails.
const LIST_TIMEOUT: Duration = Duration::from_secs(30);

/// The methods `project_tree` answers.
pub(crate) fn handles(method: &str) -> bool {
    matches!(
        method,
        method::PROJECT_TREE_LIST | method::PROJECT_TREE_WATCH
    )
}

impl Core {
    pub(crate) fn project_tree(
        &mut self,
        connection: &str,
        method: &str,
        params: &Value,
    ) -> Result<Outcome> {
        if method == method::PROJECT_TREE_LIST {
            self.project_tree_list(params)
        } else {
            self.project_tree_watch(connection, params)
        }
    }

    /// Reading a folder and the ignore rules above it can take as long as the disk or the network
    /// folder it is on, so it runs off the Core lock (ADR 0079).
    fn project_tree_list(&self, params: &Value) -> Result<Outcome> {
        let request: ProjectTreeListParams = parameters(params, "project tree list")?;
        let workspace = model::workspace(&self.store, &request.workspace_id)?;
        let hooks = Arc::clone(&self.hooks);
        Ok(Outcome::Offload(Offload::new(
            "Project folder listing timed out",
            LIST_TIMEOUT,
            move || {
                hooks.before_disk_work(method::PROJECT_TREE_LIST);
                let listing = open_root(&workspace.path)?
                    .list(
                        &request.path,
                        request.show_ignored.unwrap_or(false),
                        PROJECT_TREE_ENTRIES,
                    )
                    .map_err(project_error)?;
                serde_json::to_value(ProjectTreeListResult {
                    workspace_id: request.workspace_id,
                    path: request.path,
                    entries: listing.entries,
                    truncated: listing.truncated,
                })
                .map_err(|_| errors::internal("Project tree serialization failed"))
            },
            |_, listed| listed.map(Outcome::Reply),
        )))
    }

    /// Starting the event stream asks the system's file-event service, which can take
    /// seconds on a busy machine, and the first listing reads each watched folder. Both run
    /// off the Core lock (ADR 0079); the result is applied under it.
    fn project_tree_watch(&mut self, connection: &str, params: &Value) -> Result<Outcome> {
        let request: ProjectTreeWatchParams = parameters(params, "project tree watch")?;
        if request.paths.len() > PROJECT_TREE_WATCHES {
            return Err(errors::invalid("Too many project folders to watch"));
        }
        let workspace = model::workspace(&self.store, &request.workspace_id)?;
        let key = (connection.to_owned(), request.workspace_id.clone());
        if request.paths.is_empty() {
            self.project_watches.folders.remove(&key);
            return watch_reply(request).map(Outcome::Reply);
        }
        let plan = self.project_watches.plan(&request.workspace_id);
        let root = PathBuf::from(workspace.path);
        let paths = request.paths.clone();
        Ok(Outcome::Offload(Offload::new(
            "Project watch timed out",
            WATCH_TIMEOUT,
            move || prepare_watch(&root, &paths, plan),
            move |core, prepared| {
                core.apply_project_watch(key, prepared?)?;
                watch_reply(request).map(Outcome::Reply)
            },
        )))
    }

    pub(super) fn project_root(&self, workspace_id: &str) -> Result<ProjectRoot> {
        let workspace = model::workspace(&self.store, workspace_id)?;
        open_root(&workspace.path)
    }
}

fn open_root(workspace: &str) -> Result<ProjectRoot> {
    ProjectRoot::open(Path::new(workspace)).map_err(errors::workspace_root)
}

fn watch_reply(request: ProjectTreeWatchParams) -> Result<Value> {
    serde_json::to_value(ProjectTreeWatchResult {
        workspace_id: request.workspace_id,
        paths: request.paths,
    })
    .map_err(|_| errors::internal("Project watch serialization failed"))
}

/// Maps confinement and naming failures to invalid parameters, keeping real
/// I/O failures distinct.
pub(super) fn project_error(error: io::Error) -> errors::Error {
    match error.kind() {
        io::ErrorKind::NotFound => errors::not_found(error.to_string()),
        io::ErrorKind::InvalidInput
        | io::ErrorKind::PermissionDenied
        | io::ErrorKind::AlreadyExists
        | io::ErrorKind::NotADirectory
        | io::ErrorKind::IsADirectory
        | io::ErrorKind::DirectoryNotEmpty => errors::invalid(error.to_string()),
        _ => errors::io(error),
    }
}
