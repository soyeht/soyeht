//! The worktree a move made, and its removal (contract 26, sections 8.2 and 9.2).
//!
//! `move.worktree.clean` and the cancel of an arrival remove it through `WorktreePort::clean`,
//! which refuses a worktree with changes or one a process uses, and the move keeps it then and
//! says so. The port runs off the Core lock (ADR 0079).

use super::{stage, status};
use crate::{
    core::Core,
    dispatch::Outcome,
    errors::{self, Error, Result},
    model,
    offload::{Offload, SharedPort},
    tasks::worktree::{CleanOutcome, WorktreePort, named},
};
use serde_json::Value;
use soyeht_protocol::{
    MoveSide, MoveState, MoveWorktreeCleanParams, MoveWorktreeCleanResult, method,
};
use soyeht_store::moves::{self, MoveRow};
use std::{path::PathBuf, time::Duration};

/// A list, a process scan and a removal, plus a wait behind other users of `wt`.
const CLEAN_TIMEOUT: Duration = Duration::from_secs(300);

/// What removing a move's worktree needs, copied under the lock.
pub(super) struct Worktree {
    repository: PathBuf,
    /// The worktree itself, as the worktree program names it. A stop of the engine between the
    /// making of the worktree and the recording of it leaves none here: the branch is the name,
    /// and the program is asked where it is (never to make it).
    root: Option<PathBuf>,
    branch: String,
}

/// The worktree of a move that has made one, from what the move recorded when it made it: the
/// repository it belongs to, the branch and, when it was recorded, the worktree. It does not
/// depend on the pane or the workspace, which the person may have closed since: the move can
/// always be cancelled, and the worktree it made always cleaned.
pub(super) fn of(row: &MoveRow) -> Option<Worktree> {
    // A source's row names the folder it captured, which is the person's own: a move makes and
    // removes worktrees on the target only.
    if row.side != MoveSide::Target {
        return None;
    }
    // A clone that was not adopted names a folder of its own and no project: nothing of a worktree.
    row.workspace_id.as_ref()?;
    // A branch of any other name may be checked out in a worktree of the person or of another
    // move: with no worktree recorded, only the move's own branch says which one is its.
    if row.worktree.is_none() {
        let own = format!("/{}", row.move_id);
        row.branch
            .as_ref()
            .filter(|branch| branch.starts_with("soyeht/move/") && branch.ends_with(&own))?;
    }
    Some(Worktree {
        repository: PathBuf::from(row.repository.as_deref()?),
        root: row.worktree.as_deref().map(PathBuf::from),
        branch: row.branch.clone()?,
    })
}

/// What removing the worktree of a move came to.
pub(super) enum Removal {
    /// The worktree program answered, or there was nothing of the move's to remove.
    Done(CleanOutcome),
    /// The branch is checked out in the project's own folder, which is never removed and is not a
    /// worktree the move made: nothing stayed, so the move does not say `worktree_kept`.
    Foreign,
    /// The worktree could not be looked for, so nothing is known of it: no removal was tried, and
    /// the move does not say that a worktree was kept.
    Unknown(Error),
}

/// Where the worktree to remove is, or why none is.
enum Target {
    Root(PathBuf),
    /// The branch has no worktree: there is nothing to remove.
    Nothing,
    /// The branch is checked out where the move did not make it.
    Foreign,
}

/// Removes the worktree, off the lock. Only a worktree the move can prove it made goes: the one it
/// recorded, or the one the move's own branch is checked out in, never the project's own folder. A
/// worktree is never made to be removed: when the move did not record it, the program is only
/// asked where the branch is.
pub(super) fn remove(
    worktrees: &SharedPort<dyn WorktreePort>,
    worktree: &Worktree,
) -> Result<Removal> {
    worktrees.with(|port| {
        let root = match target(port, worktree) {
            Ok(Target::Root(root)) => root,
            Ok(Target::Nothing) => {
                return Ok(Removal::Done(CleanOutcome {
                    cleaned: true,
                    reason: None,
                }));
            }
            Ok(Target::Foreign) => return Ok(Removal::Foreign),
            Err(error) => return Ok(Removal::Unknown(error)),
        };
        port.clean(&worktree.repository, &root, &worktree.branch)
            .map(Removal::Done)
    })
}

fn target(port: &mut dyn WorktreePort, worktree: &Worktree) -> Result<Target> {
    if let Some(root) = &worktree.root {
        return Ok(Target::Root(root.clone()));
    }
    // The worktree was made and the engine stopped before it was recorded.
    let Some(found) = port.locate(&worktree.repository, &worktree.branch)? else {
        return Ok(Target::Nothing);
    };
    // Both as the system names them: a link or a different spelling of the folder is the same.
    Ok(if named(&found) == named(&worktree.repository) {
        Target::Foreign
    } else {
        Target::Root(found)
    })
}

/// `move.worktree.clean`.
pub(super) fn worktree_clean(core: &mut Core, connection: &str, params: &Value) -> Result<Outcome> {
    let request: MoveWorktreeCleanParams = model::typed_params(params)?;
    let row = match stage::open_target(
        core,
        connection,
        method::MOVE_WORKTREE_CLEAN,
        params,
        &request.move_id,
    )? {
        stage::Opened::Row(row) => row,
        stage::Opened::Repeated(result) => return Ok(Outcome::Reply(result)),
    };
    if matches!(
        row.state,
        MoveState::Materializing | MoveState::Arrived | MoveState::Starting
    ) {
        return Err(errors::pane_busy("The move is still active"));
    }
    let Some(worktree) = of(&row) else {
        return answer(
            core,
            connection,
            params,
            CleanOutcome {
                cleaned: false,
                reason: Some("The move has no worktree".into()),
            },
        )
        .map(Outcome::Reply);
    };
    let worktrees = core.worktrees.clone();
    let (connection, params) = (connection.to_owned(), params.clone());
    Ok(Outcome::Offload(Offload::new(
        "Worktree cleanup timed out",
        CLEAN_TIMEOUT,
        move || remove(&worktrees, &worktree),
        move |core, removal| {
            let outcome = match removal? {
                Removal::Done(outcome) => outcome,
                Removal::Foreign => CleanOutcome {
                    cleaned: false,
                    reason: Some("The branch is checked out in the project's own folder".into()),
                },
                Removal::Unknown(error) => return Err(error),
            };
            answer(core, &connection, &params, outcome).map(Outcome::Reply)
        },
    )))
}

fn answer(
    core: &mut Core,
    connection: &str,
    params: &Value,
    outcome: CleanOutcome,
) -> Result<Value> {
    let result = model::to_value(&MoveWorktreeCleanResult {
        cleaned: outcome.cleaned,
        reason: outcome.reason,
    })?;
    let stored = result.clone();
    core.mutate(connection, method::MOVE_WORKTREE_CLEAN, params, move |_| {
        Ok((stored, Vec::new()))
    })?;
    Ok(result)
}

/// After a cancel: removes the worktree in the background. One that holds changes is kept, and
/// the move says so with the reason `worktree_kept`, which the person reads.
pub(super) fn after_cancel(core: &mut Core, row: &MoveRow, worktree: Worktree) -> Result<()> {
    let worktrees = core.worktrees.clone();
    let id = row.move_id.clone();
    core.spawn_background(
        format!("move-worktree:{id}"),
        move || remove(&worktrees, &worktree),
        move |core, outcome| keep_or_forget(core, &id, outcome),
    )
}

/// Whether the worktree stayed, for the person to be told: it did when the program refused its
/// removal or failed it, not when nothing of the move's was found or the lookup itself failed.
fn kept(removal: &Result<Removal>) -> bool {
    match removal {
        Ok(Removal::Done(outcome)) => !outcome.cleaned,
        Ok(Removal::Foreign) => false,
        Ok(Removal::Unknown(error)) => {
            soyeht_platform::log::failure("engine.move_worktree_lookup_failed", error);
            false
        }
        Err(error) => {
            soyeht_platform::log::failure("engine.move_worktree_clean_failed", error);
            true
        }
    }
}

fn keep_or_forget(core: &mut Core, move_id: &str, removal: Result<Removal>) -> Result<()> {
    if !kept(&removal) {
        return Ok(());
    }
    let Some(mut row) = moves::get(&core.store, move_id).map_err(errors::storage)? else {
        return Ok(());
    };
    row.reason = Some("worktree_kept".into());
    row.updated_unix = core.now_unix();
    let event = status::updated(&row, false)?;
    stage::save_engine_row(core, &row, serde_json::json!({}), vec![event])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tasks::worktree::PreparedWorktree;
    use std::path::Path;
    use std::sync::{Arc, Mutex};

    /// What a worktree program was asked, and what it answers to a lookup.
    #[derive(Default)]
    struct Calls {
        /// The methods that make a worktree, in the order they were asked.
        made: Vec<&'static str>,
        cleaned: Vec<PathBuf>,
    }

    struct Port {
        /// `None`: the lookup fails.
        found: Option<Option<PathBuf>>,
        calls: Arc<Mutex<Calls>>,
    }

    impl Port {
        fn make(&self, method: &'static str, branch: &str) -> PreparedWorktree {
            self.calls.lock().unwrap().made.push(method);
            PreparedWorktree {
                path: "/made".into(),
                branch: branch.into(),
            }
        }
    }

    impl WorktreePort for Port {
        fn prepare(&mut self, _: &Path, branch: &str) -> Result<PreparedWorktree> {
            Ok(self.make("prepare", branch))
        }

        fn prepare_received(&mut self, _: &Path, branch: &str) -> Result<PreparedWorktree> {
            Ok(self.make("prepare_received", branch))
        }

        fn locate(&mut self, _: &Path, _: &str) -> Result<Option<PathBuf>> {
            self.found
                .clone()
                .ok_or_else(|| errors::internal("listing"))
        }

        fn clean(&mut self, _: &Path, worktree: &Path, _: &str) -> Result<CleanOutcome> {
            self.calls.lock().unwrap().cleaned.push(worktree.to_owned());
            Ok(CleanOutcome {
                cleaned: true,
                reason: None,
            })
        }
    }

    fn removal(
        repository: &Path,
        recorded: Option<&str>,
        found: Option<Option<PathBuf>>,
    ) -> (Result<Removal>, Arc<Mutex<Calls>>) {
        let calls = Arc::default();
        let port: SharedPort<dyn WorktreePort> = SharedPort::new(Box::new(Port {
            found,
            calls: Arc::clone(&calls),
        }));
        let worktree = Worktree {
            repository: repository.to_owned(),
            root: recorded.map(PathBuf::from),
            branch: "move/one".into(),
        };
        (remove(&port, &worktree), calls)
    }

    fn done(removal: Result<Removal>) -> CleanOutcome {
        match removal.unwrap() {
            Removal::Done(outcome) => outcome,
            Removal::Foreign | Removal::Unknown(_) => panic!("not a removal"),
        }
    }

    #[test]
    fn a_worktree_is_removed_as_recorded_or_found_by_listing_and_never_made() {
        let one = PathBuf::from("/repo/.wt/one");
        // Recorded, so it is not even asked where it is; not recorded, so it is found by listing.
        for (recorded, found) in [
            (Some("/repo/.wt/one"), Some(None)),
            (None, Some(Some(one.clone()))),
        ] {
            let (result, calls) = removal(Path::new("/repo"), recorded, found);
            assert!(done(result).cleaned);
            let calls = calls.lock().unwrap();
            assert_eq!(calls.cleaned, std::slice::from_ref(&one));
            assert!(calls.made.is_empty());
        }
    }

    #[test]
    fn a_branch_with_no_worktree_has_nothing_to_remove_and_nothing_is_kept() {
        let (result, calls) = removal(Path::new("/repo"), None, Some(None));
        assert!(!kept(&Ok(Removal::Done(done(result)))));
        let calls = calls.lock().unwrap();
        assert!(calls.cleaned.is_empty());
        assert!(calls.made.is_empty());
    }

    #[test]
    fn a_lookup_that_fails_removes_nothing_and_says_no_worktree_was_kept() {
        let (result, calls) = removal(Path::new("/repo"), None, None);
        assert!(matches!(result, Ok(Removal::Unknown(_))));
        assert!(!kept(&result));
        let calls = calls.lock().unwrap();
        assert!(calls.cleaned.is_empty());
        assert!(calls.made.is_empty());
    }

    /// The commits of an arrival are another machine's: its worktree is asked for by the method
    /// that runs no filter, never by the one for the person's own branch.
    #[test]
    fn the_worktree_of_an_arrival_is_asked_for_as_received_work() {
        let calls: Arc<Mutex<Calls>> = Arc::default();
        let port: SharedPort<dyn WorktreePort> = SharedPort::new(Box::new(Port {
            found: None,
            calls: Arc::clone(&calls),
        }));
        super::super::materialize::checkout(&port, Path::new("/repo"), "move/one").unwrap();
        assert_eq!(calls.lock().unwrap().made, ["prepare_received"]);
    }

    #[test]
    fn a_removal_that_fails_or_is_refused_is_kept() {
        assert!(kept(&Err(errors::internal("remove"))));
        assert!(kept(&Ok(Removal::Done(CleanOutcome {
            cleaned: false,
            reason: Some("Worktree has uncommitted changes".into()),
        }))));
    }

    #[test]
    fn the_projects_own_folder_is_never_removed_by_whatever_name() {
        let folder = std::env::temp_dir().join(format!("sn-clean-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&folder).unwrap();
        let spellings = [
            folder.clone(),
            folder.join("."),
            folder.join("..").join(folder.file_name().unwrap()),
        ];
        for found in spellings {
            let (result, calls) = removal(&folder, None, Some(Some(found)));
            // Refused, and not a worktree that stayed: the move says nothing was kept.
            assert!(matches!(result, Ok(Removal::Foreign)));
            assert!(!kept(&result));
            assert!(calls.lock().unwrap().cleaned.is_empty());
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_move_that_still_needs_its_worktree_keeps_it_and_another_branch_is_not_its_own() {
        let (mut core, directory) = crate::test_panes::core_with_agent(&[]);
        let (conn, _events) = crate::test_panes::handshaken_connection(&mut core);
        let mut row = super::super::receive::test_row("move-clean-state");
        row.workspace_id = Some("workspace".into());
        row.repository = Some(directory.to_string_lossy().into_owned());
        for persons in ["feature", "feature/move-clean-state"] {
            row.branch = Some(persons.into());
            assert!(of(&row).is_none(), "anyone may have checked it out");
        }
        row.branch = Some("soyeht/move/feature/move-clean-state".into());
        assert!(
            of(&row).is_some(),
            "the engine stopped before it recorded it"
        );

        row.worktree = Some(directory.join("wt").to_string_lossy().into_owned());
        assert!(of(&row).is_some());

        for (index, state) in [MoveState::Materializing, MoveState::Arrived]
            .into_iter()
            .enumerate()
        {
            row.state = state.clone();
            stage::save_engine_row(&mut core, &row, serde_json::json!({}), Vec::new()).unwrap();
            let params = serde_json::json!({
                "moveId": "move-clean-state",
                "idempotencyKey": format!("clean-{index}"),
            });
            let error = worktree_clean(&mut core, &conn, &params)
                .map(drop)
                .unwrap_err();
            assert_eq!(
                errors::kind(&error),
                soyeht_protocol::ErrorKind::PaneBusy,
                "{state:?}"
            );
        }
        crate::test_paths::remove_after(core, directory);
    }
}
