//! The end of a move's references (contract 26, section 5.1): after `moveKeepDays` the engine
//! deletes them, on either side of a move, from the repositories its moves used. It looks when it
//! starts and then every few hours, and runs git off the Core lock.

use super::{first_and_every, rules};
use crate::{
    core::Core,
    errors::{self, Result},
    streak::Streak,
};
use soyeht_platform::log::{self, Failure as _};
use soyeht_protocol::{MoveSide, MoveState, limits};
use soyeht_store::moves::{self, MoveRow};
use soyeht_vcs::carry::{self, Refusal};
use std::{collections::BTreeSet, path::Path, time::Duration};

/// How often the references are looked over, in seconds, after the look at the start.
const EXPIRE_EVERY: i64 = 6 * 3600;

/// When the references were last looked over, and the failures of those looks.
pub(super) struct Looks {
    last_ms: Option<i64>,
    failures: Streak,
}

impl Default for Looks {
    fn default() -> Self {
        Self {
            last_ms: None,
            failures: Streak::once(),
        }
    }
}

/// Whether a move reads its references again: its commit compares the folder with them, and the
/// arrival makes the branch from what they hold.
fn reads_its_references(row: &MoveRow) -> bool {
    match row.side {
        MoveSide::Source => matches!(
            row.state,
            MoveState::Preparing | MoveState::Prepared | MoveState::Committing
        ),
        MoveSide::Target => row.state == MoveState::Materializing,
    }
}

/// The tick's look, when it is due. An engine that holds no move made no reference.
pub(super) fn expire(core: &mut Core) -> Result<()> {
    let now_ms = core.now_ms();
    if !first_and_every(
        &mut core.move_progress().references.last_ms,
        now_ms,
        EXPIRE_EVERY,
    ) {
        return Ok(());
    }
    let recorded = moves::repositories(&core.store).map_err(errors::storage)?;
    if recorded.is_empty() {
        return Ok(());
    }
    // A project also has the references of a move whose own folder is gone, such as a worktree.
    let mut folders: BTreeSet<String> = recorded.into_iter().flatten().collect();
    let workspaces = core.store.workspaces().map_err(errors::storage)?;
    folders.extend(workspaces.into_iter().map(|workspace| workspace.path));
    let keep: Vec<String> = moves::open(&core.store)
        .map_err(errors::storage)?
        .into_iter()
        .filter(reads_its_references)
        .map(|row| row.move_id)
        .collect();
    // Not a step of a move, so its key does not begin as theirs do (`working`): it keeps nothing
    // awake.
    core.spawn_background(
        "references-of-moves-expiry".into(),
        move || Ok(remove(&folders, &keep)),
        |core, failed: Result<Option<errors::Error>>| {
            let looks = &mut core.move_progress().references;
            match failed? {
                Some(error) => {
                    if looks.failures.fail(&error.failure_kind()) {
                        log::failure("engine.move_references_kept", &error);
                    }
                }
                None => {
                    looks.failures.succeed();
                }
            }
            Ok(())
        },
    )
}

/// Looks over every folder, and gives the first failure. A folder that is gone or holds no
/// repository has no reference to delete.
fn remove(folders: &BTreeSet<String>, keep: &[String]) -> Option<errors::Error> {
    let kept = Duration::from_secs(limits::MOVE_KEEP_DAYS as u64 * 86400);
    let mut failure = None;
    for folder in folders {
        match carry::expire(Path::new(folder), &rules(), kept, keep) {
            Ok(_) | Err(carry::Error::Refused(Refusal::NoRepository)) => {}
            Err(error) => {
                failure.get_or_insert_with(|| super::check::failure(error));
            }
        }
    }
    failure
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{offload::Background, test_panes::core_with_agent};
    use soyeht_protocol::MovePeer;
    use std::process::Command;

    fn git(folder: &Path, arguments: &[&str]) -> String {
        let output = Command::new("git")
            .current_dir(folder)
            .args(arguments)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env("GIT_AUTHOR_NAME", "Person")
            .env("GIT_AUTHOR_EMAIL", "person@example.invalid")
            .env("GIT_COMMITTER_NAME", "Person")
            .env("GIT_COMMITTER_EMAIL", "person@example.invalid")
            // Long past every limit.
            .env("GIT_COMMITTER_DATE", "@1000000000 +0000")
            .output()
            .unwrap();
        assert!(output.status.success(), "git {arguments:?} failed");
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    }

    fn repository(folder: &Path, move_id: &str) {
        std::fs::create_dir_all(folder).unwrap();
        git(folder, &["init", "-q", "-b", "main"]);
        git(folder, &["commit", "-q", "--allow-empty", "-m", "first"]);
        let name = format!("refs/soyeht/move/{move_id}/work");
        git(folder, &["update-ref", &name, "HEAD"]);
    }

    fn references(folder: &Path) -> String {
        git(
            folder,
            &["for-each-ref", "--format=%(refname)", "refs/soyeht"],
        )
    }

    #[test]
    fn a_look_deletes_the_old_references_of_the_moves_that_no_longer_read_them() {
        let (mut core, directory) = core_with_agent(&[]);
        core.background = Background::inline();
        let done = directory.join("done");
        let open = directory.join("open");
        repository(&done, "done");
        repository(&open, "open");
        // The workspace of the test is over `directory`; the folder of this move is gone.
        repository(&directory, "gone");
        for (move_id, folder, state) in [
            ("done", &done, MoveState::Committed),
            ("open", &open, MoveState::Prepared),
            ("gone", &directory.join("removed"), MoveState::Committed),
        ] {
            let peer = MovePeer {
                engine_id: "other".into(),
                name: "Studio".into(),
            };
            let row = MoveRow {
                state,
                repository: Some(folder.to_string_lossy().into_owned()),
                ..super::super::prepare::row_of_a_test(&core, move_id, "agent", peer).unwrap()
            };
            super::super::prepare::write(&mut core, &row, false, None, serde_json::json!({}))
                .unwrap();
        }
        // Through the tick's work, which is what runs it in the engine.
        super::super::advance(&mut core).unwrap();
        assert_eq!(references(&done), "");
        assert_eq!(references(&directory), "");
        assert_eq!(references(&open), "refs/soyeht/move/open/work");
    }
}
