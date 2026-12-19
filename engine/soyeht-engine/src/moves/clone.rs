//! A project this machine does not have (contract 26, section 5.2, slice M11): `move.materialize`
//! of a move received with `clone` first clones the origin the manifest names, with this machine's
//! own credentials, into a project of its own, and goes on from there as for any other project.
//!
//! The clone is the person's decision, as the trust of the worktree is: it needs `trustWorktree`
//! from a connection that may decide, and the new folder is then trusted (the person chose to bring
//! the project here). It runs off the Core lock through `soyeht_vcs::carry::clone`, in a folder of
//! the move's own that is renamed into place when it is whole, so a clone that fails or is cut by a
//! stop of the engine leaves no project behind. The origin is the sender's text: only the address
//! of a remote repository is cloned, never a path or a program (`remote`).

use super::{
    check,
    materialize::{self, materializing},
    refused_by_target, stage, status,
};
use crate::{
    core::Core,
    errors::{self, Result},
    model, project_folder, project_trust, workspaces,
};
use serde_json::json;
use soyeht_protocol::{
    MovePhase, MoveRefusal, ProjectTrust, ProjectTrustChangedDraft, ProjectTrustChoice, Workspace,
};
use soyeht_store::moves::{self, MoveRow};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use uuid::Uuid;

/// The longest a clone may take: a large project over a slow connection.
const CLONE_DEADLINE: Duration = Duration::from_secs(1800);
/// What git may print on a clone.
const OUTPUT_BYTES: usize = 16 << 20;
/// The protocols a clone may speak. A program-backed one (`ext::`) is not among them.
const PROTOCOLS: &str = "https:ssh:git";

/// Whether `origin` is the address of a remote repository that a clone may be asked for. `local`
/// also takes a path or a `file` address, which only a test has.
pub(super) fn remote(origin: &str, local: bool) -> bool {
    if origin.is_empty()
        || origin.starts_with('-')
        || origin.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return false;
    }
    if local {
        return true;
    }
    match origin.split_once("://") {
        Some((scheme, rest)) => {
            matches!(
                scheme.to_ascii_lowercase().as_str(),
                "https" | "ssh" | "git"
            ) && !rest.is_empty()
        }
        None => scp_like(origin),
    }
}

/// `user@host:path`, as git reads an address with no scheme: a host and a path, and not a drive
/// letter or a `::` transport.
fn scp_like(origin: &str) -> bool {
    let Some((host, path)) = origin.split_once(':') else {
        return false;
    };
    let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
    host.len() > 1
        && !path.is_empty()
        && !path.starts_with(':')
        && !host.contains('/')
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

/// The project's name: the last part of the address, as the person would call it. Its folder is
/// named from it by `project_folder`.
fn name_of(origin: &str) -> String {
    let last = origin
        .trim_end_matches('/')
        .rsplit(['/', ':'])
        .next()
        .unwrap_or_default();
    let last = last.strip_suffix(".git").unwrap_or(last);
    if last.chars().any(char::is_alphanumeric) {
        last.to_owned()
    } else {
        "project".to_owned()
    }
}

/// What `move.materialize` of a move with no project here does: the answer is `materializing`
/// and the clone is the first of its steps. The project's folder is made, empty, and recorded on
/// the move's row before git fills it, so a stop of the engine in the middle of the clone leaves a
/// folder the move names and `cancelled` removes (`abandoned`).
pub(super) fn begin(core: &mut Core, row: &MoveRow, trust: bool) -> Result<()> {
    let manifest = errors::required(row.manifest.clone(), "The move has no manifest")?;
    let mut row = row.clone();
    let id = row.move_id.clone();
    let folder = match project_folder::reserve(&core.directory, &name_of(&manifest.origin)) {
        Ok(folder) => folder,
        Err(error) => return materialize::fail(core, row, &failed(&error)),
    };
    row.repository = Some(folder.to_string_lossy().into_owned());
    row.updated_unix = core.now_unix();
    if let Err(error) = stage::save_engine_row(core, &row, json!({}), Vec::new()) {
        remove(core, folder)?;
        return Err(error);
    }
    let (origin, protocols) = (
        manifest.origin.clone(),
        protocols(core.hooks.clone_local_origins()),
    );
    status::progress(core, &id, MovePhase::Cloning, 0, 0, true);
    let key = materialize::work_key(&id, "clone");
    // A clone may take as long as its deadline: a thread of its own, not one of the four workers
    // the terminal's flushes also need.
    core.background.run_alone(&key);
    core.spawn_background(
        key,
        move || place(&origin, &folder, protocols),
        move |core, cloned| {
            let Some(mut row) = materializing(core, &id)? else {
                // The move was ended while it cloned: what it made is of no one.
                if let Ok(folder) = cloned {
                    remove(core, folder)?;
                }
                return Ok(());
            };
            let folder = match cloned {
                Ok(folder) => folder,
                Err(error) => return materialize::fail(core, row, &error),
            };
            match adopt(core, &mut row, &folder) {
                Ok(()) => materialize::begin(core, &row, folder, trust),
                Err(error) => materialize::fail(core, row, &error),
            }
        },
    )
}

fn protocols(local: bool) -> String {
    if local {
        format!("{PROTOCOLS}:file")
    } else {
        PROTOCOLS.to_owned()
    }
}

/// Clones `origin` into `folder`, which the move reserved, and returns the folder as the engine
/// names it from now on. A clone that fails leaves nothing: the folder goes with it.
fn place(origin: &str, folder: &Path, protocols: String) -> Result<PathBuf> {
    let (parent, name) = folder
        .parent()
        .zip(folder.file_name().and_then(|name| name.to_str()))
        .ok_or_else(|| failed(&errors::invalid("The project's folder has no name")))?;
    let limits = soyeht_process::Limits::new(CLONE_DEADLINE, OUTPUT_BYTES);
    let cloned = soyeht_vcs::carry::clone(origin, parent, name, &protocols, limits)
        .map_err(|error| failed(&check::failure(error)))?;
    soyeht_platform::fs::canonicalize(&cloned).map_err(|error| {
        remove_folder(&cloned);
        failed(&errors::io(error))
    })
}

/// A folder this engine made and no one owns now.
fn remove_folder(folder: &Path) {
    // ignored: a folder that stays is a clone no move owns; the failure that led here is what the
    // move reports, and a folder that is already gone is the usual case
    std::fs::remove_dir_all(folder).unwrap_or_default();
}

fn remove(core: &mut Core, folder: PathBuf) -> Result<()> {
    core.spawn_background(
        format!("move-clone-remove:{}", folder.display()),
        move || {
            remove_folder(&folder);
            Ok(())
        },
        |_, removed| removed,
    )
}

/// The folder a move that ended made for a clone no project owns: the row names it and no
/// workspace does yet, which `adopt` does in the same change that makes the project.
pub(super) fn abandoned(row: &MoveRow) -> Option<PathBuf> {
    match (&row.workspace_id, &row.repository) {
        (None, Some(folder)) => Some(PathBuf::from(folder)),
        _ => None,
    }
}

/// After a move ended: removes the folder of a clone no project owns, off the lock.
pub(super) fn after_cancel(core: &mut Core, row: &MoveRow) -> Result<()> {
    match abandoned(row) {
        Some(folder) => remove(core, folder),
        None => Ok(()),
    }
}

fn failed(error: &errors::Error) -> errors::Error {
    soyeht_platform::log::failure("engine.move_clone_failed", error);
    refused_by_target(MoveRefusal::CloneFailed, "The project could not be cloned")
}

/// Under the lock: the cloned folder becomes a project of this engine, trusted, and the move's row
/// names it, in one change.
fn adopt(core: &mut Core, row: &mut MoveRow, folder: &Path) -> Result<()> {
    let path = folder.to_string_lossy().into_owned();
    let workspace = Workspace {
        workspace_id: Uuid::new_v4().to_string(),
        name: name_of(
            &row.manifest
                .as_ref()
                .map(|m| m.origin.clone())
                .unwrap_or_default(),
        ),
        path: path.clone(),
        layout: json!({"panes":[]}),
    };
    let mut saved = row.clone();
    saved.workspace_id = Some(workspace.workspace_id.clone());
    saved.repository = Some(path.clone());
    saved.updated_unix = core.now_unix();
    let trusted = model::pending(&ProjectTrustChangedDraft {
        workspace_ids: vec![workspace.workspace_id.clone()],
        trust: ProjectTrust::Trusted,
    })?;
    let root = project_trust::root_of(&path);
    let adopted = saved.clone();
    let mutation = crate::ports::StorePort::mutate(
        &mut core.store,
        "engine-move",
        &Uuid::new_v4().to_string(),
        "transition",
        move |tx| {
            soyeht_store::project_trust::decide(tx, &root, &ProjectTrustChoice::Trusted)?;
            let result = workspaces::insert(tx, &workspace, vec![trusted])?;
            moves::save(tx, &adopted)?;
            Ok(result)
        },
    )
    .map_err(errors::storage)?;
    // The row names the project only once the change that made it is kept.
    *row = saved;
    core.publish(&mutation.events)
}

/// The refusal that a clone needs the person's `trustWorktree`.
pub(super) fn refuse_untrusted() -> errors::Error {
    refused_by_target(
        MoveRefusal::FolderNotTrusted,
        "A cloned project is trusted by the person: ask again with trustWorktree",
    )
}

/// Whether the request that asked for the clone may decide it.
pub(super) fn decided(core: &Core, connection: &str, trust_worktree: Option<bool>) -> bool {
    trust_worktree == Some(true) && core.authorize_project_trust(connection).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_address_of_a_remote_repository_is_cloned() {
        for good in [
            "https://github.com/soyeht/soyeht",
            "https://github.com/soyeht/soyeht.git",
            "ssh://git@host.example/team/repo.git",
            "git://host.example/repo",
            "git@github.com:soyeht/soyeht.git",
            "host.example:repo",
        ] {
            assert!(remote(good, false), "{good}");
        }
        for bad in [
            "",
            "/Users/me/project",
            "./project",
            "../project",
            "~/project",
            "C:\\code\\project",
            "C:/code/project",
            "file:///tmp/project",
            "ext::sh -c touch% /tmp/x",
            "fd::3",
            "-u./x",
            "--upload-pack=touch /tmp/x",
            "https://host/repo name",
            "https://",
            "http-less",
            "https://host/\nrepo",
            "git@host:",
        ] {
            assert!(!remote(bad, false), "{bad:?}");
        }
        assert!(remote("/tmp/origin.git", true));
        assert!(!remote("--upload-pack=x", true));
    }

    #[test]
    fn the_folder_is_named_as_the_person_would_call_the_project() {
        assert_eq!(name_of("https://github.com/soyeht/soyeht.git"), "soyeht");
        assert_eq!(name_of("git@github.com:soyeht/My_Repo.git"), "My_Repo");
        assert_eq!(name_of("https://host/a/b/"), "b");
        assert_eq!(name_of("https://host/..git"), "project");
        assert_eq!(name_of("host:../.."), "project");
    }

    #[test]
    fn a_folder_no_workspace_owns_is_the_one_the_row_names_before_the_project_exists() {
        let mut row = MoveRow {
            move_id: "m".into(),
            side: soyeht_protocol::MoveSide::Target,
            state: soyeht_protocol::MoveState::Materializing,
            pane_id: None,
            workspace_id: None,
            peer: soyeht_protocol::MovePeer {
                engine_id: "e".into(),
                name: "n".into(),
            },
            reason: None,
            branch: None,
            repository: None,
            worktree: None,
            head: None,
            manifest: None,
            commit_seq: None,
            committed_unix: None,
            created_unix: 0,
            updated_unix: 0,
        };
        assert_eq!(abandoned(&row), None, "nothing is made before the folder");
        row.repository = Some("/data/projects/origin".into());
        assert_eq!(
            abandoned(&row),
            Some(PathBuf::from("/data/projects/origin"))
        );
        row.workspace_id = Some("w".into());
        assert_eq!(
            abandoned(&row),
            None,
            "a project of the engine is never removed"
        );
    }
}
