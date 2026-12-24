//! The end of a move's references (contract 26, section 5.1): `moveKeepDays` after the move's row
//! was last written, the engine deletes the references it holds a row for. It looks when it starts
//! and then every few hours, and runs git off the Core lock. A move whose references it deleted is
//! recorded, and is looked for again only if its row is written again.

use super::{first_and_every, rules};
use crate::{
    core::Core,
    errors::{self, Result},
    hooks::days_in_seconds,
    streak::Streak,
};
use soyeht_platform::log::{self, Failure as _};
use soyeht_protocol::{MoveSide, MoveState, limits};
use soyeht_store::moves::{self, Written};
use soyeht_vcs::carry;
use std::{collections::BTreeMap, path::Path};

/// How often the references are looked over, in seconds, after the look at the start.
const EXPIRE_EVERY: i64 = 6 * 3600;

/// The key of the job a look runs.
const JOB: &str = "references-of-moves-expiry";

/// The folders a look visits, each with the moves whose references there are old enough and when
/// each move's row was written.
type Due = BTreeMap<String, BTreeMap<String, i64>>;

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
fn reads_its_references(row: &Written) -> bool {
    match row.side {
        MoveSide::Source => matches!(
            row.state,
            MoveState::Preparing | MoveState::Prepared | MoveState::Committing
        ),
        MoveSide::Target => row.state == MoveState::Materializing,
    }
}

/// The folders the moves themselves name, and no other: a source's captured folder, a target's
/// project. The age of a move is that of its row, on this engine's clock.
fn due(core: &Core) -> Result<Due> {
    let kept = days_in_seconds(limits::MOVE_KEEP_DAYS);
    let before = core
        .now_unix()
        .saturating_sub(i64::try_from(kept).unwrap_or(i64::MAX));
    let mut due = Due::new();
    for row in moves::references_due(&core.store, before).map_err(errors::storage)? {
        if reads_its_references(&row) {
            continue;
        }
        let folder = match (row.repository, &row.side, row.workspace_id) {
            (Some(folder), _, _) => Some(folder),
            // A source's row from before it recorded its folder.
            (None, MoveSide::Source, Some(id)) => core
                .store
                .workspace(&id)
                .map_err(errors::storage)?
                .map(|workspace| workspace.path),
            _ => None,
        };
        if let Some(folder) = folder {
            let moves = due.entry(folder).or_default();
            moves.insert(row.move_id, row.updated_unix);
        }
    }
    Ok(due)
}

/// The tick's look, when it is due. With no move old enough it starts no job and runs no git.
pub(super) fn expire(core: &mut Core) -> Result<()> {
    let now_ms = core.now_ms();
    if !first_and_every(
        &mut core.move_progress().references.last_ms,
        now_ms,
        EXPIRE_EVERY,
    ) {
        return Ok(());
    }
    let due = due(core)?;
    if due.is_empty() {
        return Ok(());
    }
    // A folder may be on a disk that hangs, so the look holds none of the shared workers. It is
    // not a step of a move, so its key does not begin as theirs do (`working`): it keeps nothing
    // awake.
    core.background.run_alone(JOB);
    core.spawn_background(
        JOB.into(),
        move || Ok(remove(&due)),
        |core, ended: Result<(Removed, Option<errors::Error>)>| {
            let (removed, failed) = ended?;
            moves::references_removed(&core.store, &removed).map_err(errors::storage)?;
            let looks = &mut core.move_progress().references;
            match failed {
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

/// The moves whose references are gone, each with when its row was written.
type Removed = Vec<(String, i64)>;

/// Deletes what is due, folder by folder, and gives the moves it deleted for with the first
/// failure: a folder that fails does not stop the others. A folder that is gone or holds no
/// repository has nothing to delete now, and is looked at again (its disk may come back).
fn remove(due: &Due) -> (Removed, Option<errors::Error>) {
    let rules = rules();
    let mut removed = Removed::new();
    let mut failure = None;
    for (folder, moves) in due {
        let ids = moves.keys().cloned().collect();
        match carry::delete_references(Path::new(folder), &rules, &ids) {
            Ok(_) => removed.extend(moves.iter().map(|(id, written)| (id.clone(), *written))),
            Err(carry::Error::Refused(carry::Refusal::NoRepository)) => {}
            Err(error) => {
                failure.get_or_insert_with(|| super::check::failure(error));
            }
        }
    }
    (removed, failure)
}

#[cfg(all(test, unix))]
mod tests {
    use super::{super::prepare, *};
    use crate::{
        dispatch::Outcome,
        offload::Background,
        ports::testing::FixedClock,
        test_panes::{core_with_agent, handshaken_connection},
    };
    use serde_json::json;
    use soyeht_protocol::{MovePeer, method};
    use soyeht_store::moves::MoveRow;
    use std::{process::Command, sync::Arc, time::Duration};

    const DAY: i64 = 86400;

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
            .output()
            .unwrap();
        assert!(output.status.success(), "git {arguments:?} failed");
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    }

    /// A repository with one commit and a reference of each move of `moves`.
    fn repository(folder: &Path, moves: &[&str]) {
        std::fs::create_dir_all(folder).unwrap();
        git(folder, &["init", "-q", "-b", "main"]);
        git(folder, &["commit", "-q", "--allow-empty", "-m", "first"]);
        for move_id in moves {
            let name = format!("refs/soyeht/move/{move_id}/work");
            git(folder, &["update-ref", &name, "HEAD"]);
        }
    }

    fn references(folder: &Path) -> Vec<String> {
        git(
            folder,
            &["for-each-ref", "--format=%(refname)", "refs/soyeht"],
        )
        .lines()
        .map(str::to_owned)
        .collect()
    }

    /// Writes a move's row as last written `days` days ago.
    fn held(core: &mut Core, move_id: &str, days: i64, change: impl FnOnce(&mut MoveRow)) {
        let peer = MovePeer {
            engine_id: "other".into(),
            name: "Studio".into(),
        };
        let mut row = prepare::row_of_a_test(core, move_id, "agent", peer).unwrap();
        row.state = MoveState::Committed;
        row.updated_unix = core.now_unix() - days * DAY;
        change(&mut row);
        super::super::stage::save_engine_row(core, &row, json!({}), Vec::new()).unwrap();
    }

    fn at(folder: &Path) -> impl FnOnce(&mut MoveRow) {
        let folder = folder.to_string_lossy().into_owned();
        |row| row.repository = Some(folder)
    }

    #[test]
    fn a_look_deletes_the_references_of_the_old_moves_it_holds_and_of_no_other() {
        let (mut core, directory) = core_with_agent(&[]);
        core.background = Background::inline();
        let done = directory.join("done");
        repository(
            &done,
            &["old", "young", "open", "arriving", "no-row", "subfolder"],
        );
        std::fs::create_dir_all(done.join("sub")).unwrap();
        held(&mut core, "old", 31, at(&done));
        held(&mut core, "young", 29, at(&done));
        held(&mut core, "subfolder", 31, at(&done.join("sub")));
        held(&mut core, "open", 31, |row| {
            row.state = MoveState::Prepared;
            row.repository = Some(done.to_string_lossy().into_owned());
        });
        held(&mut core, "arriving", 31, |row| {
            row.side = MoveSide::Target;
            row.state = MoveState::Materializing;
            row.repository = Some(done.to_string_lossy().into_owned());
        });
        // The workspace of the test is over `directory`: a source's row with no folder of its own
        // is looked for there.
        repository(&directory, &["unrecorded", "no-row"]);
        held(&mut core, "unrecorded", 31, |row| row.repository = None);
        // Through the tick's work, which is what runs it in the engine.
        super::super::advance(&mut core).unwrap();
        assert_eq!(
            references(&done),
            [
                "refs/soyeht/move/arriving/work",
                "refs/soyeht/move/no-row/work",
                "refs/soyeht/move/open/work",
                "refs/soyeht/move/young/work",
            ]
        );
        assert_eq!(references(&directory), ["refs/soyeht/move/no-row/work"]);
    }

    #[test]
    fn a_look_after_a_clean_one_starts_no_job_until_the_row_is_written_again() {
        let (mut core, directory) = core_with_agent(&[]);
        core.background = Background::inline();
        let done = directory.join("done");
        repository(&done, &["old"]);
        held(&mut core, "old", 32, at(&done));
        expire(&mut core).unwrap();
        assert!(references(&done).is_empty());
        // Not inline: a job that started would still be running, or waiting to be applied.
        core.background = Background::default();
        core.move_progress().references.last_ms = None;
        expire(&mut core).unwrap();
        assert!(core.background.done_of(JOB).is_none());
        assert!(!core.background.any_under(JOB));
        held(&mut core, "old", 31, at(&done));
        assert_eq!(due(&core).unwrap().len(), 1);
    }

    #[test]
    fn a_look_runs_on_a_thread_of_its_own() {
        let (mut core, directory) = core_with_agent(&[]);
        core.background = Background::default();
        let done = directory.join("done");
        repository(&done, &["old"]);
        held(&mut core, "old", 31, at(&done));
        expire(&mut core).unwrap();
        // Only a job that runs alone has a signal of its own.
        let job = core.background.done_of(JOB).unwrap();
        assert!(job.wait(Duration::from_secs(60)));
    }

    #[test]
    fn a_folder_with_no_repository_is_looked_at_again() {
        let (mut core, directory) = core_with_agent(&[]);
        core.background = Background::inline();
        let gone = directory.join("gone");
        held(&mut core, "gone", 31, at(&gone));
        expire(&mut core).unwrap();
        assert_eq!(due(&core).unwrap().len(), 1);
    }

    #[test]
    fn a_repository_that_fails_does_not_stop_the_others() {
        let (mut core, directory) = core_with_agent(&[]);
        core.background = Background::inline();
        // Looked over in the order of their names.
        let stuck = directory.join("a-stuck");
        let done = directory.join("b-done");
        repository(&stuck, &["stuck"]);
        repository(&done, &["done"]);
        std::fs::write(stuck.join(".git/refs/soyeht/move/stuck/work.lock"), "").unwrap();
        held(&mut core, "stuck", 31, at(&stuck));
        held(&mut core, "done", 31, at(&done));
        expire(&mut core).unwrap();
        assert_eq!(references(&stuck), ["refs/soyeht/move/stuck/work"]);
        assert!(references(&done).is_empty());
        // The one that was done is not looked for again; the one that failed is.
        let left: Vec<String> = due(&core).unwrap().into_keys().collect();
        assert_eq!(left, [stuck.to_string_lossy().into_owned()]);
    }

    #[test]
    fn an_engine_with_no_old_move_starts_no_look_and_so_runs_no_git() {
        let (mut core, directory) = core_with_agent(&[]);
        // Not inline, so a job that started would still be there to be seen.
        core.background = Background::default();
        repository(&directory, &["no-row"]);
        for days in [None, Some(29)] {
            if let Some(days) = days {
                held(&mut core, "young", days, |_| {});
            }
            assert!(due(&core).unwrap().is_empty(), "{days:?}");
            core.move_progress().references.last_ms = None;
            expire(&mut core).unwrap();
            assert!(!core.background.any_under(JOB));
        }
    }

    #[test]
    fn the_references_a_move_prepared_here_made_go_once_it_is_old() {
        let (mut core, directory) = core_with_agent(&[]);
        core.background = Background::inline();
        let project = directory.join("project");
        repository(&project, &[]);
        git(
            &project,
            &["remote", "add", "origin", "https://example.invalid/p.git"],
        );
        std::fs::write(project.join("work.txt"), "uncommitted\n").unwrap();
        core.panes.get_mut("agent").unwrap().stored.pane.cwd =
            project.to_string_lossy().into_owned();
        let (connection, _messages) = handshaken_connection(&mut core);
        let ask = |core: &mut Core, method: &str, params: serde_json::Value| {
            let request = json!({"jsonrpc":"2.0","id":"ask","method":method,"params":params});
            let answered = core.dispatch(&connection, request).unwrap();
            assert!(matches!(answered, Outcome::Reply(_)), "{method}");
        };
        ask(
            &mut core,
            method::MOVE_PREPARE,
            json!({"moveId":"move","paneId":"agent","idempotencyKey":"prepare",
                "peer":{"engineId":"other","name":"Studio"}}),
        );
        let row = moves::get(&core.store, "move").unwrap().unwrap();
        assert_eq!(row.state, MoveState::Prepared, "{:?}", row.reason);
        assert_eq!(references(&project), ["refs/soyeht/move/move/work"]);
        ask(
            &mut core,
            method::MOVE_CANCEL,
            json!({"moveId":"move","idempotencyKey":"cancel"}),
        );
        core.clock = Arc::new(FixedClock(core.now_ms() + 31 * DAY * 1000));
        super::super::advance(&mut core).unwrap();
        assert!(references(&project).is_empty());
    }
}
