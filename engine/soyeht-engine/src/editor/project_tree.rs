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

/// Longest a request may take to list folders, or to start a watch and list its folders, before it
/// fails.
const TREE_TIMEOUT: Duration = Duration::from_secs(30);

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
            self.project_tree_list(connection, params)
        } else {
            self.project_tree_watch(connection, params)
        }
    }

    /// Reading a folder and the ignore rules above it can take as long as the disk or the network
    /// folder it is on, so it runs off the Core lock (ADR 0079).
    fn project_tree_list(&self, connection: &str, params: &Value) -> Result<Outcome> {
        let request: ProjectTreeListParams = parameters(params, "project tree list")?;
        let workspace = model::workspace(&self.store, &request.workspace_id)?;
        let hooks = Arc::clone(&self.hooks);
        let key = (connection.to_owned(), request.workspace_id.clone());
        let path = request.path.clone();
        Ok(Outcome::Offload(Offload::new(
            "Project folder listing timed out",
            TREE_TIMEOUT,
            move || {
                hooks.before_disk_work(method::PROJECT_TREE_LIST);
                let root = open_root(&workspace.path)?;
                let fingerprint = root.fingerprint(&request.path).map_err(project_error)?;
                let listing = root
                    .list(
                        &request.path,
                        request.show_ignored.unwrap_or(false),
                        PROJECT_TREE_ENTRIES,
                    )
                    .map_err(project_error)?;
                let value = serde_json::to_value(ProjectTreeListResult {
                    workspace_id: request.workspace_id,
                    path: request.path,
                    entries: listing.entries,
                    truncated: listing.truncated,
                })
                .map_err(|_| errors::internal("Project tree serialization failed"))?;
                Ok((value, fingerprint))
            },
            move |core, listed| {
                let (value, fingerprint) = listed?;
                // ignored: a workspace closed while listing needs no remembered fingerprint
                if core.clients.contains_key(&key.0)
                    && model::workspace(&core.store, &key.1).is_ok()
                {
                    core.project_watches.record_listed(key, path, fingerprint);
                }
                Ok(Outcome::Reply(value))
            },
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
            self.project_watches.forget(&key);
            return watch_reply(request).map(Outcome::Reply);
        }
        let plan = self.project_watches.plan(&request.workspace_id);
        let root = PathBuf::from(workspace.path);
        let paths = request.paths.clone();
        Ok(Outcome::Offload(Offload::new(
            "Project watch timed out",
            TREE_TIMEOUT,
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
pub(crate) fn project_error(error: io::Error) -> errors::Error {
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
