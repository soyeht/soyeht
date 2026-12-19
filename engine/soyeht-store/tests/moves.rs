#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use serde_json::json;
use soyeht_protocol::{MovePeer, MoveSide, MoveState};
use soyeht_store::{database::Store, moves};
use support::Profile;

fn row(move_id: &str, pane: &str, state: MoveState) -> moves::MoveRow {
    moves::MoveRow {
        move_id: move_id.into(),
        side: MoveSide::Source,
        state,
        pane_id: Some(pane.into()),
        workspace_id: Some("workspace".into()),
        peer: MovePeer {
            engine_id: "engine-b".into(),
            name: "Studio".into(),
        },
        reason: None,
        branch: Some("main".into()),
        repository: None,
        worktree: None,
        head: Some("a".repeat(40)),
        manifest: None,
        commit_seq: None,
        committed_unix: None,
        created_unix: 100,
        updated_unix: 100,
    }
}

fn save(store: &mut Store, key: &str, row: &moves::MoveRow) {
    store
        .mutate("test", key, "move", |change| {
            moves::save(change, row)?;
            Ok((json!({}), Vec::new()))
        })
        .unwrap();
}

#[test]
fn a_move_is_kept_whole_and_found_by_its_id_its_pane_and_whether_it_is_open() {
    let profile = Profile::new();
    let mut store = profile.store();
    assert_eq!(moves::get(&store, "m1").unwrap(), None);
    let mut first = row("m1", "pane-a", MoveState::Preparing);
    save(&mut store, "k1", &first);
    assert_eq!(moves::get(&store, "m1").unwrap(), Some(first.clone()));

    first.state = MoveState::Released;
    first.reason = Some("cancelled".into());
    first.updated_unix = 200;
    save(&mut store, "k2", &first);
    let mut second = row("m2", "pane-a", MoveState::Prepared);
    second.created_unix = 150;
    save(&mut store, "k3", &second);

    let stored = moves::get(&store, "m1").unwrap().unwrap();
    assert_eq!(stored.state, MoveState::Released);
    assert_eq!(stored.reason.as_deref(), Some("cancelled"));
    assert!(stored.is_final());
    assert_eq!(moves::open(&store).unwrap(), vec![second]);
}

#[test]
fn the_commit_sequence_only_grows_and_no_two_moves_share_one() {
    let profile = Profile::new();
    let mut store = profile.store();
    let mut seen = Vec::new();
    for (index, id) in ["m1", "m2", "m3"].into_iter().enumerate() {
        let mut committing = row(id, &format!("pane-{index}"), MoveState::Committed);
        committing.commit_seq = Some(moves::next_commit_seq(&store).unwrap());
        committing.committed_unix = Some(500);
        save(&mut store, &format!("key-{id}"), &committing);
        seen.push(committing.commit_seq.unwrap());
    }
    assert_eq!(seen, [1, 2, 3]);
    let held = moves::get(&store, "m2").unwrap().unwrap();
    assert_eq!((held.commit_seq, held.committed_unix), (Some(2), Some(500)));
    let mut clash = row("m4", "pane-9", MoveState::Committed);
    clash.commit_seq = Some(2);
    let attempt = store.mutate("test", "key-clash", "move", |change| {
        moves::save(change, &clash)?;
        Ok((json!({}), Vec::new()))
    });
    assert!(attempt.is_err());
}

#[test]
fn a_move_survives_the_store_being_opened_again() {
    let profile = Profile::new();
    {
        let mut store = profile.store();
        save(&mut store, "k1", &row("m1", "pane-a", MoveState::Prepared));
    }
    let store = profile.store();
    assert_eq!(moves::open(&store).unwrap().len(), 1);
}

#[test]
fn the_moves_sent_to_an_engine_are_the_committed_ones_of_the_branch() {
    let profile = Profile::new();
    let mut store = profile.store();
    let mut sent = row("m1", "pane-1", MoveState::Released);
    sent.commit_seq = Some(moves::next_commit_seq(&store).unwrap());
    save(&mut store, "key-m1", &sent);
    // A move that never committed, one of another branch and one to another engine do not count.
    save(
        &mut store,
        "key-m2",
        &row("m2", "pane-2", MoveState::Released),
    );
    let mut other_branch = row("m3", "pane-3", MoveState::Committed);
    other_branch.branch = Some("feat".into());
    other_branch.commit_seq = Some(moves::next_commit_seq(&store).unwrap());
    save(&mut store, "key-m3", &other_branch);
    let found = moves::sent_to(&store, "engine-b", "main").unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].move_id, "m1");
    assert!(
        moves::sent_to(&store, "engine-c", "main")
            .unwrap()
            .is_empty()
    );
}

/// The `moves` table as `041-moves.sql` made it on main, before it had the columns that record
/// where an arrival's work is.
fn downgrade_to_the_first_moves_table(profile: &Profile) {
    let connection = profile.connection();
    connection.execute_batch("DROP TABLE moves;").unwrap();
    connection
        .execute_batch(include_str!("../migrations/041-moves.sql"))
        .unwrap();
    let columns: Vec<String> = connection
        .prepare("SELECT name FROM pragma_table_info('moves')")
        .unwrap()
        .query_map([], |column| column.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert!(!columns.contains(&"repository".to_string()));
    assert!(!columns.contains(&"worktree".to_string()));
}

#[test]
fn a_database_that_ran_the_first_moves_migration_gains_the_columns_of_the_arrivals_work() {
    let profile = Profile::new();
    drop(profile.store());
    downgrade_to_the_first_moves_table(&profile);
    // A move the engine wrote before the columns existed.
    profile
        .connection()
        .execute(
            "INSERT INTO moves (move_id, side, state, pane_id, workspace_id, peer_engine_id, \
             peer_name, branch, head, created_unix, updated_unix) \
             VALUES ('old', 'target', 'receiving', 'pane-a', 'workspace', 'engine-b', 'Studio', \
             'main', 'abc', 100, 100)",
            [],
        )
        .unwrap();

    let mut store = profile.store();
    let version: u32 = store
        .connection()
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, soyeht_store::database::SCHEMA_VERSION);
    let old = moves::get(&store, "old").unwrap().unwrap();
    assert_eq!((old.repository, old.worktree), (None, None));

    let mut arrival = row("new", "pane-b", MoveState::Receiving);
    arrival.side = MoveSide::Target;
    arrival.repository = Some("/work/project".into());
    arrival.worktree = Some("/work/project-worktrees/main".into());
    save(&mut store, "k-new", &arrival);
    let kept = moves::get(&store, "new").unwrap().unwrap();
    assert_eq!(kept.repository.as_deref(), Some("/work/project"));
    assert_eq!(
        kept.worktree.as_deref(),
        Some("/work/project-worktrees/main")
    );
}
