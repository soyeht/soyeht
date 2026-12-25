//! A project this machine does not have (contract 26, section 5.2, slice M11): `move.materialize`
//! of a move received with `clone` first clones the origin the manifest names, with this machine's
//! own credentials, into a project of its own, and goes on from there as for any other project.
//!
//! The clone is the person's decision, as the trust of the worktree is: it needs `trustWorktree`
//! from a connection that may decide, and the new folder is then trusted (the person chose to bring
//! the project here). It runs off the Core lock through `soyeht_vcs::carry::clone`, in a folder of
//! the move's own that the move's row names and that takes the project's name only when it is
//! whole, so a clone that fails or is cut by a stop of the engine leaves no project behind, and a
//! name is never free while git may still write under it. A killed engine takes its git with it
//! (`soyeht_process`), and a folder that stayed all the same is removed by the sweep (`sweep`).
//! The origin is the sender's text: only the address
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
    MovePhase, MoveRefusal, MoveSide, MoveState, ProjectTrust, ProjectTrustChangedDraft,
    ProjectTrustChoice, Workspace, data_directory::PROJECTS_DIRECTORY,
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
/// What the folder of a clone's own is named before the id of its move. No project's folder has
/// it: `project_folder` makes names of letters, digits and hyphens only.
const STAGING_PREFIX: &str = ".soyeht-clone-";
/// How often the folders of clones are looked over, in seconds, after the look at the start.
const SWEEP_EVERY: i64 = 600;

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

/// The folder the clone of a move is made in, beside the projects: the move's own, so no other
/// folder, and no other move, ever has its name.
fn staging_of(projects: &Path, move_id: &str) -> PathBuf {
    projects.join(format!("{STAGING_PREFIX}{move_id}"))
}

/// The clone folders in `projects`, each with the id of its move.
fn staged(projects: &Path) -> Result<Vec<(String, PathBuf)>> {
    let entries = match std::fs::read_dir(projects) {
        Ok(entries) => entries,
        // No project was ever made here.
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(errors::io(error)),
    };
    let mut found = Vec::new();
    for entry in entries {
        let entry = entry.map_err(errors::io)?;
        let name = entry.file_name();
        if let Some(move_id) = name
            .to_str()
            .and_then(|name| name.strip_prefix(STAGING_PREFIX))
        {
            found.push((move_id.to_owned(), entry.path()));
        }
    }
    Ok(found)
}

/// At the first tick and then every [`SWEEP_EVERY`] seconds: removes the clone folders that no
/// move is cloning into (`left_over`). A move that ends removes its own (`after_cancel`); this
/// is for one whose removal failed, or that something wrote again after it.
pub(super) fn sweep(core: &mut Core) -> Result<()> {
    let now_ms = core.now_ms();
    if !core.move_progress().sweep_due(now_ms, SWEEP_EVERY) {
        return Ok(());
    }
    let projects = core.directory.join(PROJECTS_DIRECTORY);
    core.spawn_background(
        "move-clone-sweep".into(),
        move || staged(&projects),
        |core, found| {
            for (move_id, folder) in found? {
                let held = moves::get(&core.store, &move_id).map_err(errors::storage)?;
                if left_over(held.as_ref()) {
                    remove(core, folder, Some("engine.move_clone_swept"))?;
                }
            }
            Ok(())
        },
    )
}

/// Whether the clone folder of a move is nobody's: the move is one this engine holds as the
/// target, so the folder is one it made, and it is not cloning. A folder of no move it holds
/// only looks like one of its own, and is left alone.
fn left_over(held: Option<&MoveRow>) -> bool {
    held.is_some_and(|row| row.side == MoveSide::Target && row.state != MoveState::Materializing)
}

/// What `move.materialize` of a move with no project here does: the answer is `materializing`
/// and the clone is the first of its steps. The clone is made in the folder of the move's own and
/// that folder is recorded on the move's row before git starts, so a stop of the engine in the
/// middle of the clone leaves a folder the move names and `cancelled` removes (`abandoned`). It
/// takes the project's name only when it is whole, in the same change that makes the project
/// (`adopt`): a name is never free while git may still write under it.
pub(super) fn begin(core: &mut Core, row: &MoveRow, trust: bool) -> Result<()> {
    let manifest = errors::required(row.manifest.clone(), "The move has no manifest")?;
    let mut row = row.clone();
    let id = row.move_id.clone();
    let root = match project_folder::projects_root(&core.directory) {
        Ok(root) => root,
        Err(error) => return materialize::fail(core, row, &failed(&error)),
    };
    let staging = staging_of(&root, &id);
    row.repository = Some(staging.to_string_lossy().into_owned());
    row.updated_unix = core.now_unix();
    stage::save_engine_row(core, &row, json!({}), Vec::new())?;
    let (origin, protocols) = (
        manifest.origin.clone(),
        protocols(core.hooks.clone_local_origins()),
    );
    let whole = core.hooks.move_clone_whole();
    status::progress(core, &id, MovePhase::Cloning, 0, 0, true);
    let key = materialize::work_key(&id, "clone");
    // A clone may take as long as its deadline: a thread of its own, not one of the four workers
    // the terminal's flushes also need.
    core.background.run_alone(&key);
    core.spawn_background(
        key,
        move || place(&origin, &staging, protocols, whole),
        move |core, cloned| {
            let Some(mut row) = materializing(core, &id)? else {
                // The move was ended while it cloned, and ending it removed the folder it named.
                return Ok(());
            };
            let staged = match cloned {
                Ok(staged) => staged,
                Err(error) => return materialize::fail(core, row, &error),
            };
            match adopt(core, &mut row, &staged) {
                Ok(folder) => materialize::begin(core, &row, folder, trust),
                Err(error) => materialize::fail(core, row, &error),
            }
        },
    )
}

/// What git's `GIT_ALLOW_PROTOCOL` takes for a command that reaches the origin of a move: the
/// clone of a target and the push of a source.
pub(super) fn protocols(local: bool) -> String {
    if local {
        format!("{PROTOCOLS}:file")
    } else {
        PROTOCOLS.to_owned()
    }
}

/// Clones `origin` into `staging`, the folder the move's row names, which git makes, and returns
/// it as the engine names it. A clone that fails leaves nothing of its own; the folder is the
/// move's, and the move's row removes it.
fn place(
    origin: &str,
    staging: &Path,
    protocols: String,
    whole: Box<dyn FnOnce() + Send>,
) -> Result<PathBuf> {
    let (parent, name) = staging
        .parent()
        .zip(staging.file_name().and_then(|name| name.to_str()))
        .ok_or_else(|| failed(&errors::invalid("The project's folder has no name")))?;
    let limits = soyeht_process::Limits::new(CLONE_DEADLINE, OUTPUT_BYTES);
    let environment = crate::agents::environment::git_probe;
    let cloned = soyeht_vcs::carry::clone(origin, parent, name, &protocols, environment, limits)
        .map_err(|error| failed(&check::failure(error)))?;
    // The clone is whole and has no name yet.
    whole();
    soyeht_platform::fs::canonicalize(&cloned).map_err(|error| failed(&errors::io(error)))
}

/// A folder this engine made for a move that ended, and no one owns now.
fn remove_folder(folder: &Path) -> Result<()> {
    match std::fs::remove_dir_all(folder) {
        Ok(()) => Ok(()),
        // The usual case: the folder was never made, or is already gone.
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(errors::io(error)),
    }
}

/// Removes `folder` off the lock and logs `said`, if given, once it is gone. A folder that stays
/// fails its job, which the background says once for each folder and kind of failure and not
/// again at every sweep (`engine.subsystem_failed`).
fn remove(core: &mut Core, folder: PathBuf, said: Option<&'static str>) -> Result<()> {
    core.spawn_background(
        format!("move-clone-remove:{}", folder.display()),
        move || remove_folder(&folder),
        move |_, removed| {
            if let (Some(event), Ok(())) = (said, &removed) {
                soyeht_platform::log::event(event, &[]);
            }
            removed
        },
    )
}

/// The folder a move that ended made for a clone no project owns: the target's row names it and
/// no workspace does yet, which `adopt` does in the same change that makes the project. A source's
/// row names a folder of the person's, which nothing of a move removes.
pub(super) fn abandoned(row: &MoveRow) -> Option<PathBuf> {
    match (&row.side, &row.workspace_id, &row.repository) {
        (MoveSide::Target, None, Some(folder)) => Some(PathBuf::from(folder)),
        _ => None,
    }
}

/// After a move ended: removes the folder of a clone no project owns, off the lock.
pub(super) fn after_cancel(core: &mut Core, row: &MoveRow) -> Result<()> {
    match abandoned(row) {
        Some(folder) => remove(core, folder, None),
        None => Ok(()),
    }
}

fn failed(error: &errors::Error) -> errors::Error {
    soyeht_platform::log::failure("engine.move_clone_failed", error);
    refused_by_target(MoveRefusal::CloneFailed, "The project could not be cloned")
}

/// Under the lock: the cloned folder takes the project's name (one rename beside its own place,
/// as `project.folder.create` makes one folder there) and becomes a project of this engine,
/// trusted, and the move's row names it, in one change. The row names the project only once that
/// change is kept; a change that fails gives the folder back to the name the row has.
fn adopt(core: &mut Core, row: &mut MoveRow, staged: &Path) -> Result<PathBuf> {
    let origin = row
        .manifest
        .as_ref()
        .map(|manifest| manifest.origin.clone())
        .unwrap_or_default();
    let root = project_folder::projects_root(&core.directory).map_err(|error| failed(&error))?;
    let folder = project_folder::name_into(&root, &name_of(&origin), staged)
        .map_err(|error| failed(&error))?;
    // The path the engine knows the folder by, as `project.folder.create` gives it.
    let path = match project_folder::canonical_text(&folder) {
        Ok(path) => path,
        Err(error) => {
            give_back(&folder, staged);
            return Err(failed(&error));
        }
    };
    let workspace = Workspace {
        workspace_id: Uuid::new_v4().to_string(),
        name: name_of(&origin),
        path: path.clone(),
        layout: json!({"panes":[]}),
    };
    let mut saved = row.clone();
    saved.workspace_id = Some(workspace.workspace_id.clone());
    saved.repository = Some(path.clone());
    saved.updated_unix = core.now_unix();
    // Only a change that was not kept gives the folder back: once it is, the folder is the
    // project's, and a failure to tell the clients of it is the request's failure alone.
    let mutation = match adopted(core, &workspace, &saved) {
        Ok(mutation) => mutation,
        Err(error) => {
            give_back(&folder, staged);
            return Err(error);
        }
    };
    *row = saved;
    core.publish(&mutation.events)?;
    Ok(folder)
}

/// The folder goes back to the name the move's row has.
fn give_back(folder: &Path, staged: &Path) {
    if let Err(back) = soyeht_platform::fs::rename_no_replace(folder, staged) {
        soyeht_platform::log::failure("engine.move_clone_return_failed", &back);
    }
}

/// The change that makes the project: its trust, the workspace and the row that names it.
fn adopted(
    core: &mut Core,
    workspace: &Workspace,
    row: &MoveRow,
) -> Result<soyeht_store::database::Mutation> {
    let trusted = model::pending(&ProjectTrustChangedDraft {
        workspace_ids: vec![workspace.workspace_id.clone()],
        trust: ProjectTrust::Trusted,
    })?;
    let root = project_trust::root_of(&workspace.path);
    let (workspace, saved) = (workspace.clone(), row.clone());
    let mutation = crate::ports::StorePort::mutate(
        &mut core.store,
        "engine-move",
        &Uuid::new_v4().to_string(),
        "transition",
        move |tx| {
            soyeht_store::project_trust::decide(tx, &root, &ProjectTrustChoice::Trusted)?;
            let result = workspaces::insert(tx, &workspace, vec![trusted])?;
            moves::save(tx, &saved)?;
            Ok(result)
        },
    )
    .map_err(errors::storage)?;
    Ok(mutation)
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

        assert!(!left_over(None), "a folder of no move is not the engine's");
        assert!(!left_over(Some(&row)), "git may be writing");
        row.state = soyeht_protocol::MoveState::Cancelled;
        assert!(left_over(Some(&row)));
        row.side = soyeht_protocol::MoveSide::Source;
        assert!(!left_over(Some(&row)), "a source clones nothing");
    }

    #[cfg(unix)]
    #[test]
    fn a_clone_folder_that_stays_fails_its_removal_and_one_that_is_gone_does_not() {
        use std::os::unix::fs::PermissionsExt as _;
        let parent = std::env::temp_dir().join(format!("soyeht-clone-stays-{}", Uuid::new_v4()));
        let folder = parent.join("clone");
        std::fs::create_dir_all(folder.join("inside")).unwrap();
        let mode = |bits| {
            std::fs::set_permissions(&parent, std::fs::Permissions::from_mode(bits)).unwrap();
        };
        mode(0o500);
        assert!(remove_folder(&folder).is_err());
        mode(0o700);
        remove_folder(&folder).unwrap();
        remove_folder(&folder).unwrap();
        std::fs::remove_dir(&parent).unwrap();
    }
}
