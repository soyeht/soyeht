use super::*;
use crate::commands::Command;
use crate::testing::{pane, pane_json, workspace};
use serde_json::json;

/// Two workspaces with an agent each, the first workspace's being its chief, and the engine saying
/// the first workspace has an avatar.
fn with_an_avatar(capabilities: Vec<Value>) -> (State, Vec<Effect>) {
    let mut state = State::default();
    let effects = state.apply(Event::Connected(Snapshot {
        workspaces: vec![workspace("w1"), workspace("w2")],
        panes: vec![pane("c1", "w1", "agent"), pane("a2", "w2", "agent")],
        capabilities,
        cursor: 1,
        ..Snapshot::default()
    }));
    let mut chief = pane_json("c1", "w1", "agent");
    chief["agent"] = json!({"harness": "claude", "version": "1", "fingerprint": "f", "options": [],
        "authMethods": [], "queue": [], "draft": false, "role": "chief"});
    state.apply(Event::Notification {
        name: EventName::PaneUpdated,
        params: json!({"pane": chief, "eventId": "9", "at": "2026-12-05T10:00:00Z"}),
    });
    state.apply(Event::Avatars(
        serde_json::from_value(json!({"avatars": [{"avatarId": "a1", "name": "Ada",
            "kind": "uploaded", "sourceHash": "0".repeat(64), "createdAt": "2026-12-05T10:00:00Z"}],
            "bindings": [{"workspaceId": "w1", "avatarId": "a1", "harness": "claude",
            "persona": "", "revision": "1"}]}))
        .unwrap(),
    ));
    (state, effects)
}

fn avatar_pane(state: &State) -> soyeht_protocol::Pane {
    state
        .panes()
        .iter()
        .find(|pane| pane.pane_id == "c1")
        .unwrap()
        .clone()
}

#[test]
fn a_connection_asks_for_the_avatars_only_of_an_engine_that_offers_them() {
    let (_, offered) = with_an_avatar(vec![json!("terminal"), json!("avatars")]);
    let (_, not_offered) = with_an_avatar(vec![json!("terminal")]);
    assert!(offered.contains(&Effect::LoadAvatars));
    assert!(!not_offered.contains(&Effect::LoadAvatars));
}

#[test]
fn an_avatar_that_changes_or_goes_with_its_workspace_is_followed() {
    let (mut state, _) = with_an_avatar(Vec::new());
    let event = json!({"eventId": "2", "at": "2026-12-05T10:00:00Z", "avatarId": "a1",
        "avatar": {"avatarId": "a1", "name": "Ada Lovelace", "kind": "uploaded",
            "sourceHash": "0".repeat(64), "createdAt": "2026-12-05T10:00:00Z"}});
    state.apply(Event::Notification {
        name: EventName::AvatarChanged,
        params: event,
    });
    assert!(state.avatar_binding_of(&avatar_pane(&state)).is_some());
    state.apply(Event::Notification {
        name: EventName::WorkspaceClosed,
        params: json!({"workspaceId": "w1", "eventId": "3", "at": "2026-12-05T10:00:00Z"}),
    });
    assert!(
        state
            .panes()
            .iter()
            .all(|pane| state.avatar_binding_of(pane).is_none())
    );
}

/// The newest page of `c1`, asked for at the read epoch `epoch`.
fn page_at(epoch: u64) -> Event {
    Event::Transcript {
        pane_id: "c1".into(),
        items: Vec::new(),
        next_cursor: None,
        newest: true,
        epoch,
    }
}

/// The page that answers the read the pane is waiting for lands: the pane is current.
fn land_and_be_current(state: &mut State) {
    land(state);
    assert!(state.agent("c1").unwrap().is_current());
}

/// The page that answers the read the pane is waiting for now.
fn land(state: &mut State) {
    let epoch = state.agent("c1").unwrap().read_epoch();
    state.apply(page_at(epoch));
}

#[test]
fn a_followed_pane_is_read_again_once_and_is_current_when_the_page_lands_whatever_is_drawn() {
    // The workspace of the avatar is the one on screen: the pane is shown, and every draw of it
    // asks the refill.
    let (mut state, _) = with_an_avatar(Vec::new());
    state.select_workspace("w1");
    assert!(state.agent("c1").unwrap().is_shown());
    let ask = Command::LoadTranscript {
        pane_id: "c1".into(),
        epoch: 1,
    };
    assert_eq!(state.follow_agent("c1", true), Some(ask));
    // A view that has read nothing is not current, and the draw does not ask a second time or
    // forget that the page is awaited.
    assert!(!state.agent("c1").unwrap().is_current());
    assert!(state.refill_transcript("c1").is_none());
    assert!(!state.agent("c1").unwrap().is_current());
    assert!(state.follow_agent("c1", true).is_none());
    land(&mut state);
    assert!(state.agent("c1").unwrap().is_current());
}

#[test]
fn a_pane_followed_from_another_workspace_is_kept_as_shown_until_it_is_let_go() {
    let (mut state, _) = with_an_avatar(Vec::new());
    state.select_workspace("w2");
    assert!(!state.agent("c1").unwrap().is_shown());
    assert!(state.follow_agent("c1", true).is_some());
    assert!(state.agent("c1").unwrap().is_shown());
    land(&mut state);
    // Selecting other workspaces does not undo it, and letting go does.
    state.select_workspace("w1");
    state.select_workspace("w2");
    assert!(state.agent("c1").unwrap().is_shown());
    state.follow_agent("c1", false);
    assert!(!state.agent("c1").unwrap().is_shown());
}

#[test]
fn a_followed_pane_is_not_current_again_after_a_reconnect_until_its_page_lands() {
    let mut state = followed_and_read();
    reconnect(&mut state);
    assert!(!state.agent("c1").unwrap().is_current());
    assert!(
        state.agent("a2").unwrap().is_current(),
        "nothing follows it"
    );
    land(&mut state);
    assert!(state.agent("c1").unwrap().is_current());
}

/// An event of the pane `c1` with the fields every event carries.
fn note(state: &mut State, name: EventName, mut params: serde_json::Value) -> Vec<Effect> {
    params["paneId"] = json!("c1");
    params["eventId"] = json!("9");
    params["at"] = json!("2026-12-05T10:00:00Z");
    state.apply(Event::Notification { name, params })
}

/// An avatar pane that is followed and read, as it is while the avatar speaks.
fn followed_and_read() -> State {
    let (mut state, _) = with_an_avatar(Vec::new());
    state.follow_agent("c1", true);
    land(&mut state);
    assert!(state.agent("c1").unwrap().is_current());
    state
}

/// The connection is lost and another begins: the snapshot queues a read of every agent.
fn reconnect(state: &mut State) -> Vec<Effect> {
    state.apply(Event::Disconnected("gone".into()));
    state.apply(Event::Connected(Snapshot {
        workspaces: vec![workspace("w1"), workspace("w2")],
        panes: vec![pane("c1", "w1", "agent"), pane("a2", "w2", "agent")],
        cursor: 2,
        ..Snapshot::default()
    }))
}

/// The request for the newest page of `c1` as the pane asks for it now.
fn ask(state: &State) -> Effect {
    Effect::LoadTranscript {
        pane_id: "c1".into(),
        epoch: state.agent("c1").unwrap().read_epoch(),
    }
}

/// The read failed: whether it is asked for again, and then as the pane asks for it now.
fn retried(state: &mut State) -> bool {
    let effects = state.apply(failed());
    assert!(effects.is_empty() || effects == [ask(state)]);
    !effects.is_empty()
}

#[test]
fn a_session_the_engine_loads_again_is_read_again_before_a_followed_pane_is_current() {
    let mut state = followed_and_read();
    // The replay replaces the stored transcript with messages of other ids: what the page brings
    // is not news, so the view is not current until it lands.
    let effects = session_started(&mut state);
    assert!(effects.contains(&ask(&state)));
    assert!(!state.agent("c1").unwrap().is_current());
    land_and_be_current(&mut state);
}

fn failed() -> Event {
    Event::TranscriptFailed {
        pane_id: "c1".into(),
    }
}

#[test]
fn a_read_that_failed_is_asked_for_again_a_few_times_and_not_without_end() {
    let (mut state, _) = with_an_avatar(Vec::new());
    // The one command the follow returned failed.
    assert!(state.follow_agent("c1", true).is_some());
    assert!(retried(&mut state));
    assert!(retried(&mut state));
    // The follow and two more: the number the client policy gives.
    assert!(!retried(&mut state));
    // A page that lands ends it, and a pane that is current asks for nothing.
    land(&mut state);
    assert!(!retried(&mut state));
}

#[test]
fn the_news_of_a_pane_does_not_spend_the_asks_of_a_read_that_may_still_land() {
    let (mut state, _) = with_an_avatar(Vec::new());
    state.follow_agent("c1", true);
    for _ in 0..5 {
        let effects = note(
            &mut state,
            EventName::PaneSessionLost,
            json!({"reason": "gone", "recovery": "resumed"}),
        );
        assert!(!effects.contains(&ask(&state)));
    }
    assert!(retried(&mut state));
}

#[test]
fn a_session_started_is_asked_for_three_times_in_all_and_a_reconnect_again() {
    let mut state = followed_and_read();
    let started = json!({"harness": "claude", "version": "1", "sessionId": "s2", "generation": 2,
        "options": []});
    let effects = note(&mut state, EventName::PaneSessionStarted, started);
    assert!(effects.contains(&ask(&state)));
    assert!(retried(&mut state));
    assert!(retried(&mut state));
    assert!(!retried(&mut state));
    // The connection begins again: the count begins again.
    let effects = reconnect(&mut state);
    assert!(effects.contains(&ask(&state)));
    assert!(retried(&mut state));
}

#[test]
fn the_read_epoch_changes_when_a_read_begins_and_not_when_one_is_asked_again() {
    let (mut state, _) = with_an_avatar(Vec::new());
    let epoch = |state: &State| state.agent("c1").unwrap().read_epoch();
    let unfollowed = epoch(&state);
    state.follow_agent("c1", true);
    let followed = epoch(&state);
    assert_ne!(followed, unfollowed);
    retried(&mut state);
    assert_eq!(epoch(&state), followed);
    land(&mut state);
    reconnect(&mut state);
    let reconnected = epoch(&state);
    assert_ne!(reconnected, followed);
    land(&mut state);
    let started = json!({"harness": "claude", "version": "1", "sessionId": "s2", "generation": 2,
        "options": []});
    note(&mut state, EventName::PaneSessionStarted, started);
    assert_ne!(epoch(&state), reconnected);
}

#[test]
fn a_read_of_the_newest_page_that_fails_for_any_reason_says_so() {
    let read = Command::LoadTranscript {
        pane_id: "c1".into(),
        epoch: 1,
    };
    for error in [crate::Error::Busy, crate::Error::Disconnected] {
        assert!(matches!(
            read.failure(&error),
            Some(Event::TranscriptFailed { pane_id }) if pane_id == "c1"
        ));
    }
}

fn turn_ended(state: &mut State) -> Vec<Effect> {
    note(
        state,
        EventName::PaneTurnEnded,
        json!({"promptId": "p1", "stopReason": "end_turn"}),
    )
}

fn session_started(state: &mut State) -> Vec<Effect> {
    note(
        state,
        EventName::PaneSessionStarted,
        json!({"harness": "claude", "version": "1", "sessionId": "s2", "generation": 2,
            "options": []}),
    )
}

#[test]
fn a_read_asked_before_a_session_replay_and_landing_after_it_does_not_cover_the_replay() {
    let mut state = followed_and_read();
    // A turn ends: the pane is read (A). The session is loaded again before the page lands: the
    // replay is read (B).
    let before = state.agent("c1").unwrap().read_epoch();
    assert!(turn_ended(&mut state).contains(&ask(&state)));
    session_started(&mut state);
    assert!(!state.agent("c1").unwrap().is_current());
    // A lands with what the pane held before the replay: it is not the page that covers it.
    state.apply(page_at(before));
    assert!(!state.agent("c1").unwrap().is_current());
    land_and_be_current(&mut state);
}

#[test]
fn a_read_asked_before_a_session_replay_and_landing_after_its_read_leaves_the_pane_current() {
    let mut state = followed_and_read();
    let before = state.agent("c1").unwrap().read_epoch();
    turn_ended(&mut state);
    session_started(&mut state);
    land(&mut state);
    assert!(state.agent("c1").unwrap().is_current());
    state.apply(page_at(before));
    assert!(state.agent("c1").unwrap().is_current());
}

fn ready(hash: &str) -> Value {
    json!({"eventId": "4", "at": "2026-12-05T10:00:00Z", "avatarId": "a1",
        "avatar": {"avatarId": "a1", "name": "Ada", "kind": "uploaded",
            "sourceHash": "0".repeat(64), "createdAt": "2026-12-05T10:00:00Z",
            "build": {"state": "ready", "packageHash": hash, "files": []}}})
}

fn fetched(effects: &[Effect]) -> usize {
    effects
        .iter()
        .filter(|effect| matches!(effect, Effect::FetchAvatarPackage(_)))
        .count()
}

#[test]
fn the_package_of_the_avatar_a_workspace_has_is_asked_for_once_for_each_build_and_again_after_a_failure()
 {
    let (mut state, _) = with_an_avatar(Vec::new());
    let change = |state: &mut State, hash: &str| {
        state.apply(Event::Notification {
            name: EventName::AvatarChanged,
            params: ready(hash),
        })
    };
    assert_eq!(fetched(&change(&mut state, &"a".repeat(64))), 1);
    // The same package told again, as a replayed event does, is not asked for again.
    assert_eq!(fetched(&change(&mut state, &"a".repeat(64))), 0);
    assert_eq!(fetched(&change(&mut state, &"b".repeat(64))), 1);
    state.apply(Event::AvatarPackage(crate::event::PackageReport {
        avatar_id: "a1".into(),
        outcome: crate::event::PackageOutcome::Failed,
    }));
    assert_eq!(fetched(&change(&mut state, &"b".repeat(64))), 1);
    // A face that could not be made again is one the engine holds no more.
    let mut failed = ready(&"b".repeat(64));
    failed["avatar"]["build"] = json!({"state": "failed", "failure": "no_face"});
    let effects = state.apply(Event::Notification {
        name: EventName::AvatarChanged,
        params: failed,
    });
    assert_eq!(effects, [Effect::ForgetAvatarPackage("a1".into())]);
    // An avatar that was deleted takes its package away.
    let gone = json!({"eventId": "5", "at": "2026-12-05T10:00:00Z", "avatarId": "a1",
        "removed": true});
    let effects = state.apply(Event::Notification {
        name: EventName::AvatarChanged,
        params: gone,
    });
    assert!(effects.contains(&Effect::ForgetAvatarPackage("a1".into())));
}

/// `avatar.changed` for `a1` with the build `build`.
fn build_changed(state: &mut State, build: Value) {
    state.apply(Event::Notification {
        name: EventName::AvatarChanged,
        params: json!({"eventId": "2", "at": "2026-12-05T10:00:00Z", "avatarId": "a1",
            "avatar": {"avatarId": "a1", "name": "Ada", "kind": "uploaded",
                "sourceHash": "0".repeat(64), "createdAt": "2026-12-05T10:00:00Z", "build": build}}),
    });
}

fn heard_step(state: &mut State, stage: &str, done: u32, total: u32) {
    state.apply(Event::Notification {
        name: EventName::AvatarBuildProgress,
        params: json!({"avatarId": "a1", "stage": stage, "done": done, "total": total}),
    });
}

#[test]
fn a_pane_says_how_the_avatars_face_is_being_made_and_why_it_was_not() {
    let (mut state, _) = with_an_avatar(Vec::new());
    // An engine that says nothing of a build: the line a pane has always had.
    assert_eq!(
        state.avatar_face_caption("a1"),
        "This avatar has no picture on this device yet"
    );
    build_changed(&mut state, json!({"state": "none"}));
    assert_eq!(
        state.avatar_face_caption("a1"),
        "This avatar has no face yet."
    );
    // A step heard before the engine said the build runs is not kept.
    heard_step(&mut state, "generate", 1, 16);
    build_changed(&mut state, json!({"state": "building"}));
    assert_eq!(state.avatar_face_caption("a1"), "Making the face");
    heard_step(&mut state, "generate", 3, 16);
    assert_eq!(
        state.avatar_face_caption("a1"),
        "Making the pictures (3 of 16)"
    );
    heard_step(&mut state, "mesh", 19, 28);
    assert_eq!(
        state.avatar_face_caption("a1"),
        "Shaping the mouth (19 of 28)"
    );
    // The end of the build forgets the step, and a failure says why.
    build_changed(&mut state, json!({"state": "failed", "failure": "no_face"}));
    assert!(
        state
            .avatar_face_caption("a1")
            .starts_with("No face was found in the picture.")
    );
    build_changed(&mut state, json!({"state": "building"}));
    assert_eq!(state.avatar_face_caption("a1"), "Making the face");
    // A step of another avatar, or of one the engine deleted, changes nothing.
    state.apply(Event::Notification {
        name: EventName::AvatarBuildProgress,
        params: json!({"avatarId": "other", "stage": "frame", "done": 1, "total": 28}),
    });
    assert_eq!(state.avatar_face_caption("a1"), "Making the face");
}

#[test]
fn an_agent_waits_while_its_own_permission_has_no_answer() {
    let (mut state, _) = with_an_avatar(Vec::new());
    let waits = |state: &State| state.agent("c1").is_some_and(crate::attention::waits);
    assert!(!waits(&state));
    let params = json!({
        "paneId": "c1", "eventId": "9", "at": "2026-12-05T10:00:00Z", "generation": 1,
        "promptId": "p1", "requestId": "r1", "toolCallId": "t1", "title": "Run",
        "detail": "", "expiresAt": "2026-12-05T10:05:00Z", "options": []
    });
    state.apply(Event::Notification {
        name: EventName::PanePermissionRequested,
        params,
    });
    assert!(waits(&state));
}

#[test]
fn closing_or_losing_a_workspace_closes_its_avatar_settings_sheet() {
    let (mut state, _) = with_an_avatar(Vec::new());
    let choices = crate::avatar_settings::Choices::default();
    state.open_avatar_settings("w1", &choices);
    assert!(state.avatar_settings().is_some());
    let closed = json!({"workspaceId": "w1"});
    state.apply(crate::testing::event(EventName::WorkspaceClosed, closed));
    assert!(state.avatar_settings().is_none());

    state.open_avatar_settings("w2", &choices);
    state.apply(Event::Connected(Snapshot {
        workspaces: vec![workspace("w1")],
        ..Snapshot::default()
    }));
    assert!(state.avatar_settings().is_none());
}

#[test]
fn disconnecting_clears_in_flight_avatar_settings_flags() {
    let (mut state, _) = with_an_avatar(Vec::new());
    let choices = crate::avatar_settings::Choices::default();
    state.open_avatar_settings("w1", &choices);
    let sheet = state.avatar_sheet.as_mut().unwrap();
    sheet.saving = crate::avatar_settings::Saving::Assigning;
    sheet.intake.working = true;
    sheet.face.busy = true;
    reconnect(&mut state);
    let sheet = state.avatar_settings().unwrap();
    assert!(!sheet.is_saving());
    assert!(!sheet.intake.working);
    assert!(!sheet.face.busy);
}

#[test]
fn late_assigned_or_renamed_leaves_another_sheet_open_while_updating_the_replica() {
    use crate::avatar_settings::{Choices, Event as AvatarEvent, Saving};
    use crate::testing::{avatar, binding, harness};

    let (mut state, _) = with_an_avatar(Vec::new());
    state.harnesses = vec![harness("claude", true)];
    state.avatars.record_avatar(avatar("a2", "Bo"));
    let choices = Choices::default();

    // Start saving w1, then open w2's sheet before the answer arrives.
    state.open_avatar_settings("w1", &choices);
    state.edit_avatar_settings(&choices, |sheet, facts| {
        sheet.set_name("Ada Lovelace", facts);
        sheet.draft.persona = "Warm.".into();
    });
    assert!(!state.save_avatar_settings(&choices).is_empty());
    state.open_avatar_settings("w2", &choices);
    state.edit_avatar_settings(&choices, |sheet, _| sheet.draft.avatar_id = "a2".into());

    // A late Assigned for w1 records w1's binding without closing or overwriting w2's sheet.
    let mut w1_bound = binding("2", "Warm.");
    w1_bound.workspace_id = "w1".into();
    let effects = state.apply(Event::Avatar(AvatarEvent::Assigned(w1_bound)));
    assert!(effects.is_empty());
    assert_eq!(
        state.avatars.binding_for("w1").map(|b| b.revision.as_str()),
        Some("2")
    );
    let sheet = state.avatar_settings().unwrap();
    assert_eq!(sheet.workspace_id, "w2");
    assert_eq!(sheet.draft.avatar_id, "a2");
    assert!(!sheet.is_saving());

    // A late Renamed for a1 updates the avatar without closing w2's sheet (idle or renaming a2).
    state.avatar_sheet.as_mut().unwrap().saving = Saving::Renaming;
    state.apply(Event::Avatar(AvatarEvent::Renamed(avatar(
        "a1",
        "Ada Lovelace",
    ))));
    assert_eq!(
        state.avatars.avatar("a1").map(|a| a.name.as_str()),
        Some("Ada Lovelace")
    );
    assert_eq!(state.avatar_settings().unwrap().workspace_id, "w2");

    // The rename that w2's sheet is waiting for closes it.
    state.apply(Event::Avatar(AvatarEvent::Renamed(avatar("a2", "Bo Two"))));
    assert!(state.avatar_settings().is_none());
    assert_eq!(
        state.avatars.avatar("a2").map(|a| a.name.as_str()),
        Some("Bo Two")
    );
}

#[test]
fn adopt_keeps_bindings_and_library_changes_recorded_while_avatar_list_is_in_flight() {
    use crate::avatar_settings::Event as AvatarEvent;
    use crate::testing::{avatar, binding};

    let mut state = State::default();
    let effects = state.apply(Event::Connected(Snapshot {
        workspaces: vec![workspace("w1"), workspace("w2")],
        capabilities: vec![json!("avatars")],
        cursor: 1,
        ..Snapshot::default()
    }));
    assert!(effects.contains(&Effect::LoadAvatars));
    // While avatar.list is in flight, w2 is bound, a3 is added, a1 is renamed, and a2 is removed.
    let mut w2_bound = binding("1", "New.");
    w2_bound.workspace_id = "w2".into();
    state.apply(Event::Avatar(AvatarEvent::Assigned(w2_bound)));
    state.apply(Event::Avatar(AvatarEvent::Created(avatar("a3", "Cara"))));
    state.apply(Event::Avatar(AvatarEvent::Renamed(avatar("a1", "Ada Two"))));
    state.apply(Event::Notification {
        name: EventName::AvatarChanged,
        params: json!({"eventId": "6", "at": "2026-12-05T10:00:00Z", "avatarId": "a2",
            "removed": true}),
    });
    // The answer of a rename of a2, sent before it was removed, does not bring it back.
    state.apply(Event::Avatar(AvatarEvent::Renamed(avatar("a2", "Bo Two"))));
    assert!(state.avatars.avatar("a2").is_none());
    // The earlier avatar.list arrives without w2 or a3, with old a1, and still listing a2.
    state.apply(Event::Avatars(
        serde_json::from_value(json!({
            "avatars": [avatar("a1", "Ada"), avatar("a2", "Bo")],
            "bindings": [{"workspaceId": "w1", "avatarId": "a1", "harness": "claude",
                "persona": "", "revision": "1"}]
        }))
        .unwrap(),
    ));
    assert_eq!(
        state.avatars.binding_for("w2").map(|b| b.persona.as_str()),
        Some("New.")
    );
    assert_eq!(
        state.avatars.avatar("a1").map(|a| a.name.as_str()),
        Some("Ada Two")
    );
    assert_eq!(
        state.avatars.avatar("a3").map(|a| a.name.as_str()),
        Some("Cara")
    );
    assert!(state.avatars.avatar("a2").is_none());
    // On a later reconnect, an untouched binding absent from avatar.list is dropped.
    reconnect(&mut state);
    state.apply(Event::Avatars(soyeht_protocol::AvatarListResult {
        avatars: Vec::new(),
        bindings: Vec::new(),
    }));
    assert!(state.avatars.binding_for("w2").is_none());
}
