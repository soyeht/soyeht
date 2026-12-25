//! A harness's own session in a move over the wire (contract 26, section 6.2): the source packs the
//! files its adapter declares, the target places them by its own declaration, and the harness loads
//! the session by id. Two real engines, the test agent keeping each session in a folder of its own
//! (`--session-folders`) and each engine declaring it (`test-session-layout`).

use super::move_arrival::{Pair, Side, pair_with};
use super::move_check::check;
use super::move_source::{status, updated};
use super::*;

const NATIVE: Side<'static> = Side {
    arguments: &["--modes", "config", "--session-folders"],
    layout: Some("same"),
};

/// The source commits and the target starts, which continues the conversation as `continue`
/// says. The event `started` of the target.
pub(super) fn start(pair: &mut Pair, id: &str) -> Value {
    start_as(pair, id, false)
}

/// [`start`], with the person's choice to continue the turn the move interrupted.
fn start_as(pair: &mut Pair, id: &str, keep_going: bool) -> Value {
    pair.from.call(
        "move.commit",
        json!({"moveId":id,"idempotencyKey":format!("commit-{id}")}),
    );
    let seq = updated(&mut pair.from, id, "committed")["commitSeq"]
        .as_str()
        .unwrap()
        .to_owned();
    let started = pair.to.call(
        "move.start",
        json!({"moveId":id,"commitSeq":seq,"continue":keep_going,"idempotencyKey":format!("start-{id}")}),
    );
    assert_eq!(started["state"], "starting");
    updated(&mut pair.to, id, "started")
}

/// The session the source's agent runs.
fn source_session(pair: &mut Pair) -> String {
    let pane = pair.pane.clone();
    pair.from.pane(&pane)["agent"]["sessionId"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// The folder in which the target keeps the sessions of the test agent.
fn target_sessions(pair: &Pair) -> PathBuf {
    pair.target.path.join("native")
}

/// The session the arrival's agent runs, once it runs one.
pub(super) fn arrival_session(pair: &mut Pair, pane: &str) -> String {
    wait_until("the agent of the arrival", || {
        pair.to.pane(pane)["agent"]["sessionId"].is_string()
    });
    pair.to.pane(pane)["agent"]["sessionId"]
        .as_str()
        .unwrap()
        .to_owned()
}

pub(super) fn arrive(pair: &mut Pair, id: &str) -> String {
    pair.carry(id);
    let arrived = pair.materialize(id, true);
    arrived["paneId"].as_str().unwrap().to_owned()
}

#[test]
fn a_session_of_a_harness_that_declares_its_files_continues_with_its_own_memory() {
    let mut pair = pair_with("native-one", &NATIVE, &NATIVE);
    let pane = pair.pane.clone();
    let sheet = check(&mut pair.from, &pane);
    assert_eq!(sheet["summary"]["nativeLikely"], true, "{sheet}");
    let manifest = pair.carry("native-a");
    let kinds: Vec<&str> = manifest["artifacts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|artifact| artifact["kind"].as_str().unwrap())
        .collect();
    assert!(kinds.contains(&"native"), "{kinds:?}");
    let arrived = pair.materialize("native-a", true);
    let pane = arrived["paneId"].as_str().unwrap().to_owned();
    let session = source_session(&mut pair);
    // Nothing is placed before the start.
    assert!(!target_sessions(&pair).join(&session).exists());
    let started = start(&mut pair, "native-a");
    assert_eq!(started["continuation"], "native");
    assert!(started["reason"].is_null(), "{started}");
    assert_eq!(arrival_session(&mut pair, &pane), session);
    assert!(
        target_sessions(&pair)
            .join(&session)
            .join("session.json")
            .is_file()
    );
    // The source's own copy stays where it was.
    assert!(pair.source_sessions().join(&session).exists());
    let row = status(&mut pair.to, "native-a");
    assert_eq!(row["continuation"], "native");
    assert!(row["reason"].is_null());
}

#[test]
fn a_target_whose_harness_is_not_the_version_that_wrote_the_files_continues_from_the_package() {
    let never = Side {
        layout: Some("never"),
        ..NATIVE
    };
    let mut pair = pair_with("native-two", &NATIVE, &never);
    let pane = arrive(&mut pair, "native-b");
    let session = source_session(&mut pair);
    let started = start(&mut pair, "native-b");
    assert_eq!(started["continuation"], "package");
    assert_eq!(started["reason"], "native_version");
    assert_ne!(arrival_session(&mut pair, &pane), session);
    assert!(!target_sessions(&pair).join(&session).exists());
}

#[test]
fn a_session_the_target_already_has_is_never_replaced() {
    let mut pair = pair_with("native-three", &NATIVE, &NATIVE);
    let pane = arrive(&mut pair, "native-c");
    let session = source_session(&mut pair);
    let mine = target_sessions(&pair).join(&session);
    fs::create_dir_all(&mine).unwrap();
    fs::write(mine.join("session.json"), "mine").unwrap();
    let started = start(&mut pair, "native-c");
    assert_eq!(started["continuation"], "package");
    assert_eq!(started["reason"], "native_refused");
    assert_eq!(
        fs::read_to_string(mine.join("session.json")).unwrap(),
        "mine"
    );
    assert_ne!(arrival_session(&mut pair, &pane), session);
}

#[test]
fn a_native_artifact_that_a_stranger_made_is_refused_and_places_nothing() {
    let mut pair = pair_with("native-four", &NATIVE, &NATIVE);
    pair.carry_stranger(
        "native-d",
        Some((
            "native",
            b"SOYEHT-NATIVE 1\n{\"adapter\":\"fake-session\",\"session\":\"../../escape\",\"files\":[]}\n",
        )),
    );
    let pane = pair.materialize("native-d", true)["paneId"]
        .as_str()
        .unwrap()
        .to_owned();
    let before = fs::read_dir(target_sessions(&pair)).unwrap().count();
    let started = start(&mut pair, "native-d");
    assert_eq!(started["continuation"], "package");
    assert_eq!(started["reason"], "native_refused");
    arrival_session(&mut pair, &pane);
    // The arrival's own agent made its session; the stranger's made none, and nothing escaped.
    let after = fs::read_dir(target_sessions(&pair)).unwrap().count();
    assert!(after <= before + 1, "{before} -> {after}");
    assert!(!pair.target.path.join("escape").exists());
}

#[test]
fn a_harness_that_cannot_load_what_was_placed_says_the_move_continued_from_the_package() {
    let (mut pair, pane, session) = lost_with("native-five", LOAD_MISSING);
    let started = start(&mut pair, "native-five");
    assert_eq!(started["continuation"], "native");
    wait_until("the move to say it was lost", || {
        status(&mut pair.to, "native-five")["reason"] == "native_lost"
    });
    let row = status(&mut pair.to, "native-five");
    assert_eq!(row["continuation"], "package");
    assert_ne!(arrival_session(&mut pair, &pane), session);
}

const LOAD_MISSING: &[&str] = &[
    "--modes",
    "config",
    "--session-folders",
    "--load",
    "missing",
];
const LOAD_FAILING: &[&str] = &[
    "--modes",
    "config",
    "--session-folders",
    "--load",
    "failing",
];
const LOAD_EXITING: &[&str] = &[
    "--modes",
    "config",
    "--session-folders",
    "--load",
    "exiting",
];
const LOAD_SILENT: &[&str] = &[
    "--modes",
    "config",
    "--session-folders",
    "--load",
    "timeout",
];

/// What a target's harness that cannot load the session the move placed does, by what it says.
fn lost_with(name: &str, arguments: &[&str]) -> (Pair, String, String) {
    let refusing = Side {
        arguments,
        ..NATIVE
    };
    let mut pair = pair_with(name, &NATIVE, &refusing);
    let pane = arrive(&mut pair, name);
    let session = source_session(&mut pair);
    (pair, pane, session)
}

/// The kinds and texts of the transcript of the arrival's pane, in order.
fn transcript(pair: &mut Pair, pane: &str) -> Vec<(String, String)> {
    pair.to
        .call("pane.transcript", json!({"paneId":pane,"limit":50}))["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| {
            (
                item["kind"].as_str().unwrap_or_default().to_owned(),
                item["text"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect()
}

#[test]
fn a_session_that_cannot_be_loaded_gets_the_package_before_the_prompt_that_says_to_continue() {
    let (mut pair, pane, session) = lost_with("native-six", LOAD_MISSING);
    let started = start_as(&mut pair, "native-six", true);
    assert_eq!(started["continuation"], "native");
    wait_until("the move to say it was lost", || {
        status(&mut pair.to, "native-six")["reason"] == "native_lost"
    });
    assert_ne!(arrival_session(&mut pair, &pane), session);
    wait_until("the continue prompt to reach the agent", || {
        transcript(&mut pair, &pane)
            .iter()
            .any(|(_, text)| text.starts_with("Echo: The move interrupted"))
    });
    let items = transcript(&mut pair, &pane);
    // What the agent was told, in order: the echo of each prompt it ran.
    let told = |start: &str| items.iter().position(|(_, text)| text.starts_with(start));
    let package = told("Echo: The user was working with");
    let go_on = told("Echo: The move interrupted your last turn");
    assert!(package.is_some() && go_on.is_some(), "{items:?}");
    assert!(package < go_on, "the package comes first: {items:?}");
}

#[test]
fn any_failure_to_load_the_placed_session_continues_from_the_package() {
    let (mut pair, pane, session) = lost_with("native-seven", LOAD_FAILING);
    start(&mut pair, "native-seven");
    wait_until("the move to say it was lost", || {
        status(&mut pair.to, "native-seven")["reason"] == "native_lost"
    });
    assert_ne!(arrival_session(&mut pair, &pane), session);
    let row = status(&mut pair.to, "native-seven");
    assert_eq!(row["continuation"], "package");
}

#[test]
fn a_harness_that_does_not_answer_the_load_in_time_continues_from_the_package() {
    let (mut pair, pane, session) = lost_with("native-eight", LOAD_SILENT);
    fs::write(pair.target.path.join("test-placed-session-load-ms"), "1500").unwrap();
    start(&mut pair, "native-eight");
    wait_until("the move to say it was lost", || {
        status(&mut pair.to, "native-eight")["reason"] == "native_lost"
    });
    assert_ne!(arrival_session(&mut pair, &pane), session);
}

#[test]
fn a_harness_that_exits_while_it_loads_the_placed_session_is_not_asked_to_load_it_again() {
    let (mut pair, pane, _) = lost_with("native-nine", LOAD_EXITING);
    start(&mut pair, "native-nine");
    wait_until("the agent to stop", || {
        pair.to.pane(&pane)["state"] == "dead"
    });
    // Whatever starts this agent next must not meet the session again: it has none, and the
    // package of the conversation waits in its place, ahead of nothing else.
    let stopped = pair.to.pane(&pane);
    assert!(stopped["agent"]["sessionId"].is_null(), "{stopped}");
    let queue = stopped["agent"]["queue"].as_array().unwrap();
    assert_eq!(queue.len(), 1, "{stopped}");
    let id = queue[0]["promptId"].as_str().unwrap();
    assert!(id.starts_with("continuation:") && !id.starts_with("continuation:move:"));
}
