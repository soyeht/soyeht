use super::{
    archive::{Left, Refused, likely, pack, place},
    arrival::{Placed, is_a_failure},
    cursor::FILES,
    layout::{Layout, SessionFile, is_session_id, same_version},
};
use crate::{agents::registry, errors};
use std::path::PathBuf;
use uuid::Uuid;

/// A folder of the test's own, taken away when the test ends.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("sn-native-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        Self(root)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // ignored: the folder is the test's own, and a leftover is no failure of what it proves.
        std::fs::remove_dir_all(&self.0).unwrap_or_default();
    }
}

fn fix_cwd(name: &str, bytes: &[u8], cwd: &str) -> Option<Vec<u8>> {
    (name != "meta.json")
        .then(|| bytes.to_vec())
        .or_else(|| Some(format!("{{\"cwd\":\"{cwd}\"}}").into_bytes()))
}

fn layout(sessions: PathBuf) -> Layout {
    Layout {
        name: "test",
        sessions,
        files: FILES,
        rewrite: Some(fix_cwd),
        accepts: same_version,
    }
}

const SESSION: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";

/// A source with one session and a target with a folder of sessions, empty.
fn pair(scratch: &Scratch) -> (Layout, Layout) {
    let (source, target) = (scratch.path("source"), scratch.path("target"));
    let folder = source.join(SESSION);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::create_dir_all(&target).unwrap();
    std::fs::write(folder.join("meta.json"), br#"{"cwd":"/old"}"#).unwrap();
    std::fs::write(folder.join("store.db"), b"database").unwrap();
    std::fs::write(folder.join("store.db-wal"), b"log").unwrap();
    (layout(source), layout(target))
}

fn packed(scratch: &Scratch, layout: &Layout) -> Vec<u8> {
    let into = scratch.path("native.bin");
    pack(layout, SESSION, &into).unwrap();
    std::fs::read(into).unwrap()
}

#[test]
fn a_move_that_arrives_without_its_harness_is_no_failure_and_any_other_reason_is_one() {
    let scratch = Scratch::new();
    let unread = || registry::prepare(&scratch.0, "nobody-has-it").unwrap_err();
    assert!(!is_a_failure(&unread()));

    std::fs::write(scratch.path("harnesses.json"), "not a list").unwrap();
    let denied = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
    let full = std::io::Error::from(std::io::ErrorKind::StorageFull);
    for error in [
        unread(),
        errors::io(denied),
        errors::io(full),
        errors::internal("no digest"),
    ] {
        assert!(is_a_failure(&error), "{error}");
    }
}

#[test]
fn a_session_packs_into_one_file_and_is_placed_whole_for_the_folder_it_runs_in_now() {
    let scratch = Scratch::new();
    let (source, target) = pair(&scratch);
    assert!(likely(&source, SESSION));
    let whole = packed(&scratch, &source);
    assert_eq!(place(&target, "m1", &whole, "/new").unwrap(), SESSION);
    let placed = target.folder_of(SESSION);
    assert_eq!(std::fs::read(placed.join("store.db")).unwrap(), b"database");
    assert_eq!(std::fs::read(placed.join("store.db-wal")).unwrap(), b"log");
    assert_eq!(
        std::fs::read_to_string(placed.join("meta.json")).unwrap(),
        r#"{"cwd":"/new"}"#
    );
    // Nothing of the move's own is left beside it.
    let names: Vec<_> = std::fs::read_dir(&target.sessions).unwrap().collect();
    assert_eq!(names.len(), 1);
}

#[test]
fn a_file_the_session_does_not_have_and_does_not_need_is_left_out() {
    let scratch = Scratch::new();
    let (source, target) = pair(&scratch);
    std::fs::remove_file(source.folder_of(SESSION).join("store.db-wal")).unwrap();
    let whole = packed(&scratch, &source);
    place(&target, "m1", &whole, "/new").unwrap();
    assert!(!target.folder_of(SESSION).join("store.db-wal").exists());
}

#[test]
fn the_source_leaves_the_artifact_out_and_says_why() {
    let scratch = Scratch::new();
    let (source, _) = pair(&scratch);
    let into = scratch.path("out.bin");
    std::fs::remove_file(source.folder_of(SESSION).join("store.db")).unwrap();
    assert_eq!(pack(&source, SESSION, &into), Err(Left::Missing));
    assert!(!likely(&source, SESSION));
    assert_eq!(pack(&source, "nowhere", &into), Err(Left::NoSession));
    assert_eq!(pack(&source, "../../etc", &into), Err(Left::NoSession));
    assert!(!into.exists());
    let mut grants = layout(source.sessions.clone());
    grants.files = &[SessionFile {
        name: "cli-config.json",
        required: true,
        grants: true,
    }];
    assert_eq!(pack(&grants, SESSION, &into), Err(Left::Grants));
}

#[cfg(unix)]
#[test]
fn a_link_or_a_file_with_another_name_is_never_read() {
    let scratch = Scratch::new();
    let (source, _) = pair(&scratch);
    let folder = source.folder_of(SESSION);
    let into = scratch.path("out.bin");
    // A link in place of a file points somewhere else: refused, not followed.
    std::fs::write(scratch.path("secret"), b"secret").unwrap();
    std::fs::remove_file(folder.join("store.db")).unwrap();
    std::os::unix::fs::symlink(scratch.path("secret"), folder.join("store.db")).unwrap();
    assert!(pack(&source, SESSION, &into).is_err());
    assert!(!likely(&source, SESSION));
    // A second name of a file kept elsewhere is refused too.
    std::fs::remove_file(folder.join("store.db")).unwrap();
    std::fs::hard_link(scratch.path("secret"), folder.join("store.db")).unwrap();
    assert_eq!(pack(&source, SESSION, &into), Err(Left::Unsafe));
    assert!(!into.exists());
}

/// An artifact written by hand: the magic line, the header and the bytes.
fn artifact(header: &str, body: &[u8]) -> Vec<u8> {
    let mut whole = format!("SOYEHT-NATIVE 1\n{header}\n").into_bytes();
    whole.extend_from_slice(body);
    whole
}

fn header(files: &str) -> String {
    format!(r#"{{"adapter":"test","session":"{SESSION}","files":{files}}}"#)
}

#[test]
fn a_stranger_artifact_is_refused_whole_and_leaves_nothing_behind() {
    let scratch = Scratch::new();
    let (_, target) = pair(&scratch);
    let both = r#"[{"name":"meta.json","bytes":2},{"name":"store.db","bytes":2}]"#;
    let cases: [(&str, Vec<u8>, Refused); 9] = [
        ("no magic", b"hello\n{}\n".to_vec(), Refused::Malformed),
        (
            "a name the declaration does not have",
            artifact(&header(r#"[{"name":"../evil","bytes":1}]"#), b"x"),
            Refused::Malformed,
        ),
        (
            "a file twice",
            artifact(
                &header(
                    r#"[{"name":"meta.json","bytes":1},{"name":"meta.json","bytes":1},{"name":"store.db","bytes":1}]"#,
                ),
                b"abc",
            ),
            Refused::Malformed,
        ),
        (
            "more bytes than the artifact has",
            artifact(&header(both), b"abc"),
            Refused::Malformed,
        ),
        (
            "bytes left over",
            artifact(&header(both), b"abcdef"),
            Refused::Malformed,
        ),
        (
            "a required file missing",
            artifact(&header(r#"[{"name":"meta.json","bytes":2}]"#), b"ab"),
            Refused::Malformed,
        ),
        (
            "another adapter",
            artifact(&header(both).replace("test", "other"), b"abcd"),
            Refused::Malformed,
        ),
        (
            "a session id that is a path",
            artifact(&header(both).replace(SESSION, "../x"), b"abcd"),
            Refused::Malformed,
        ),
        (
            "an unknown field",
            artifact(&header(both).replace('}', r#","extra":1}"#), b"abcd"),
            Refused::Malformed,
        ),
    ];
    for (what, whole, expected) in cases {
        assert_eq!(
            place(&target, "m1", &whole, "/new"),
            Err(expected),
            "{what}"
        );
        let left: Vec<_> = std::fs::read_dir(&target.sessions).unwrap().collect();
        assert!(left.is_empty(), "{what} left {left:?}");
    }
}

#[test]
fn a_file_that_can_hold_grants_is_never_placed_whatever_the_source_says() {
    let scratch = Scratch::new();
    let (source, mut target) = pair(&scratch);
    let whole = packed(&scratch, &source);
    target.files = &[
        SessionFile {
            name: "meta.json",
            required: true,
            grants: false,
        },
        SessionFile {
            name: "store.db",
            required: true,
            grants: true,
        },
    ];
    assert_eq!(place(&target, "m1", &whole, "/new"), Err(Refused::Grants));
    assert!(
        std::fs::read_dir(&target.sessions)
            .unwrap()
            .next()
            .is_none()
    );
}

#[test]
fn a_session_the_target_has_is_not_replaced_and_a_target_with_no_folder_is_not_given_one() {
    let scratch = Scratch::new();
    let (source, target) = pair(&scratch);
    let whole = packed(&scratch, &source);
    std::fs::create_dir_all(target.folder_of(SESSION)).unwrap();
    std::fs::write(target.folder_of(SESSION).join("store.db"), b"mine").unwrap();
    assert_eq!(place(&target, "m1", &whole, "/new"), Err(Refused::Exists));
    assert_eq!(
        std::fs::read(target.folder_of(SESSION).join("store.db")).unwrap(),
        b"mine"
    );
    let nowhere = layout(scratch.path("no-such-harness"));
    assert_eq!(
        place(&nowhere, "m1", &whole, "/new"),
        Err(Refused::NoFolder)
    );
    assert!(!scratch.path("no-such-harness").exists());
}

#[test]
fn placing_a_session_again_reuses_only_a_folder_the_same_move_placed() {
    let scratch = Scratch::new();
    let (source, target) = pair(&scratch);
    let whole = packed(&scratch, &source);
    assert_eq!(place(&target, "m1", &whole, "/new").unwrap(), SESSION);
    assert_eq!(place(&target, "m1", &whole, "/new").unwrap(), SESSION);
    assert_eq!(place(&target, "m2", &whole, "/new"), Err(Refused::Exists));
}

#[test]
fn an_adapter_that_cannot_fix_a_file_ends_the_placing_and_takes_its_folder_away() {
    fn fails(_: &str, _: &[u8], _: &str) -> Option<Vec<u8>> {
        None
    }
    let scratch = Scratch::new();
    let (source, mut target) = pair(&scratch);
    let whole = packed(&scratch, &source);
    target.rewrite = Some(fails);
    assert_eq!(place(&target, "m1", &whole, "/new"), Err(Refused::Rewrite));
    assert!(
        std::fs::read_dir(&target.sessions)
            .unwrap()
            .next()
            .is_none()
    );
}

#[test]
fn a_placed_session_nobody_started_an_agent_for_takes_its_folder_away() {
    let scratch = Scratch::new();
    let (_, target) = pair(&scratch);
    let whole = packed(&scratch, &layout(scratch.path("source")));
    let session = place(&target, "move-a", &whole, "/new").unwrap();
    let folder = target.folder_of(&session);
    assert!(folder.is_dir());
    let kept = Placed::new(session.clone(), target.clone());
    kept.keep();
    assert!(kept.release().is_none());
    drop(kept);
    assert!(folder.is_dir(), "an agent started on it: the harness's now");
    // The lock's side takes the removal out of the drop and runs it where it may walk the folder.
    let released = Placed::new(session.clone(), target.clone());
    assert_eq!(released.release().as_deref(), Some(folder.as_path()));
    assert!(released.release().is_none());
    drop(released);
    assert!(
        folder.is_dir(),
        "a released one removes nothing when dropped"
    );
    let dropped = Placed::new(session, target);
    drop(dropped);
    assert!(!folder.exists());
}

#[test]
fn a_session_id_is_one_plain_name() {
    assert!(is_session_id(SESSION));
    for bad in ["", "..", "a/b", "a b", "a\\b", "é"] {
        assert!(!is_session_id(bad), "{bad:?}");
    }
    assert!(!is_session_id(&"a".repeat(129)));
}

#[test]
fn only_the_same_version_of_the_harness_reads_what_another_wrote() {
    assert!(same_version("1.2.3", "1.2.3"));
    assert!(!same_version("1.2.3", "1.2.4"));
    assert!(!same_version("", ""));
}

#[test]
fn settle_updates_pane_arrival_continuation_to_package_when_native_session_is_lost() {
    use crate::{
        agents::state::MovedSession,
        moves::prepare::row_of_a_test,
        test_panes::{core_with_agent, handshaken_connection, notifications},
    };
    use soyeht_protocol::{MoveContinuation, MovePeer, MoveSide, MoveState, PaneArrival};
    use soyeht_store::moves::{self, MoveRow};

    let (mut core, directory) = core_with_agent(&[]);
    let (_connection, mut received) = handshaken_connection(&mut core);
    let peer = MovePeer {
        engine_id: "other".into(),
        name: "Studio".into(),
    };
    let row = MoveRow {
        side: MoveSide::Target,
        state: MoveState::Started,
        commit_seq: Some(1),
        ..row_of_a_test(&core, "m1", "agent", peer.clone()).unwrap()
    };
    crate::moves::stage::save_engine_row(&mut core, &row, serde_json::json!({}), Vec::new())
        .unwrap();
    let mut saved = core.pane("agent").unwrap().stored.clone();
    saved.pane.arrival = Some(PaneArrival {
        move_id: "m1".into(),
        peer,
        at: None,
        continuation: MoveContinuation::Native,
        warnings: None,
    });
    let mut state = core.agent_state("agent").unwrap();
    state.session_id = Some("fresh-session".into());
    state.moved_session = Some(MovedSession {
        move_id: "m1".into(),
        session_id: "placed-session".into(),
    });
    core.commit_agent(
        saved,
        state,
        Default::default(),
        None,
        serde_json::json!({}),
    )
    .unwrap();
    let _ = notifications(&mut received);

    super::settle::settle(&mut core).unwrap();

    let arrival = core
        .pane("agent")
        .unwrap()
        .stored
        .pane
        .arrival
        .as_ref()
        .unwrap();
    assert_eq!(arrival.continuation, MoveContinuation::Package);
    let row = moves::get(&core.store, "m1").unwrap().unwrap();
    assert_eq!(row.reason.as_deref(), Some(super::reason::LOST));
    crate::test_paths::remove_after(core, directory);
}
