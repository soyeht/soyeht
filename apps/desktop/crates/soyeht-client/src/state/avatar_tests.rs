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

fn newest_page(pane_id: &str) -> Event {
    Event::Transcript {
        pane_id: pane_id.into(),
        items: Vec::new(),
        next_cursor: None,
        newest: true,
    }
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
    };
    assert_eq!(state.follow_agent("c1", true), Some(ask));
    // A view that has read nothing is not current, and the draw does not ask a second time or
    // forget that the page is awaited.
    assert!(!state.agent("c1").unwrap().is_current());
    assert!(state.refill_transcript("c1").is_none());
    assert!(!state.agent("c1").unwrap().is_current());
    assert!(state.follow_agent("c1", true).is_none());
    state.apply(newest_page("c1"));
    assert!(state.agent("c1").unwrap().is_current());
}

#[test]
fn a_pane_followed_from_another_workspace_is_kept_as_shown_until_it_is_let_go() {
    let (mut state, _) = with_an_avatar(Vec::new());
    state.select_workspace("w2");
    assert!(!state.agent("c1").unwrap().is_shown());
    assert!(state.follow_agent("c1", true).is_some());
    assert!(state.agent("c1").unwrap().is_shown());
    state.apply(newest_page("c1"));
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
    state.apply(newest_page("c1"));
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
    state.apply(newest_page("c1"));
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

fn ask() -> Effect {
    Effect::LoadTranscript("c1".into())
}

#[test]
fn a_session_the_engine_loads_again_is_read_again_before_a_followed_pane_is_current() {
    let mut state = followed_and_read();
    // The replay replaces the stored transcript with messages of other ids: what the page brings
    // is not news, so the view is not current until it lands.
    let effects = note(
        &mut state,
        EventName::PaneSessionStarted,
        json!({"harness": "claude", "version": "1", "sessionId": "s2", "generation": 2,
            "options": []}),
    );
    assert!(effects.contains(&ask()));
    assert!(!state.agent("c1").unwrap().is_current());
    state.apply(newest_page("c1"));
    assert!(state.agent("c1").unwrap().is_current());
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
    assert_eq!(state.apply(failed()), [ask()]);
    assert_eq!(state.apply(failed()), [ask()]);
    // The follow and two more: the number the client policy gives.
    assert!(state.apply(failed()).is_empty());
    // A page that lands ends it, and a pane that is current asks for nothing.
    state.apply(newest_page("c1"));
    assert!(state.apply(failed()).is_empty());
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
        assert!(!effects.contains(&ask()));
    }
    assert_eq!(state.apply(failed()), [ask()]);
}

#[test]
fn a_session_started_is_asked_for_three_times_in_all_and_a_reconnect_again() {
    let mut state = followed_and_read();
    let started = json!({"harness": "claude", "version": "1", "sessionId": "s2", "generation": 2,
        "options": []});
    assert!(note(&mut state, EventName::PaneSessionStarted, started).contains(&ask()));
    assert_eq!(state.apply(failed()), [ask()]);
    assert_eq!(state.apply(failed()), [ask()]);
    assert!(state.apply(failed()).is_empty());
    // The connection begins again: the count begins again.
    assert!(reconnect(&mut state).contains(&ask()));
    assert_eq!(state.apply(failed()), [ask()]);
}

#[test]
fn the_read_epoch_changes_when_a_read_begins_and_not_when_one_is_asked_again() {
    let (mut state, _) = with_an_avatar(Vec::new());
    let epoch = |state: &State| state.agent("c1").unwrap().read_epoch();
    let unfollowed = epoch(&state);
    state.follow_agent("c1", true);
    let followed = epoch(&state);
    assert_ne!(followed, unfollowed);
    state.apply(failed());
    assert_eq!(epoch(&state), followed);
    state.apply(newest_page("c1"));
    reconnect(&mut state);
    let reconnected = epoch(&state);
    assert_ne!(reconnected, followed);
    state.apply(newest_page("c1"));
    let started = json!({"harness": "claude", "version": "1", "sessionId": "s2", "generation": 2,
        "options": []});
    note(&mut state, EventName::PaneSessionStarted, started);
    assert_ne!(epoch(&state), reconnected);
}

#[test]
fn a_read_of_the_newest_page_that_fails_for_any_reason_says_so() {
    let read = Command::LoadTranscript {
        pane_id: "c1".into(),
    };
    for error in [crate::Error::Busy, crate::Error::Disconnected] {
        assert!(matches!(
            read.failure(&error),
            Some(Event::TranscriptFailed { pane_id }) if pane_id == "c1"
        ));
    }
}
