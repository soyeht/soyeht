//! The face section through the replica: what the engine says, what the person chooses, and the
//! requests that follow (contract 19 sections 9 to 11).

use super::tests::{choices, replica, sent, sheet};
use super::{Command as AvatarCommand, *};
use crate::{State, pairing::Refusal};
use serde_json::json;
use soyeht_protocol::{AvatarImageProvider, AvatarModelsStatus, EventName};

fn provider(
    id: &str,
    needs_key: bool,
    endpoint: Option<&str>,
    hosts: &[&str],
) -> AvatarImageProvider {
    serde_json::from_value(json!({
        "id": id, "name": id, "summary": "Edits the picture.",
        "locality": if needs_key { "cloud" } else { "local" },
        "sends": if needs_key { json!(["picture", "text"]) } else { json!([]) },
        "license": {"name": format!("Terms of {id}")}, "needsKey": needs_key,
        "keySet": !hosts.is_empty(), "keyHosts": hosts, "endpoint": endpoint,
        "takesModel": needs_key,
    }))
    .unwrap()
}

fn models(installed: bool, installing: bool) -> AvatarModelsStatus {
    serde_json::from_value(json!({
        "models": [{"id": "face-detector", "bytes": "29000000", "installed": installed}],
        "installing": installing,
    }))
    .unwrap()
}

/// The engine's answer to the reading of the screen: two image services, with no key kept.
fn what_it_has(installed: bool) -> Event {
    Event::FaceRead {
        providers: vec![
            provider("local", false, Some("http://127.0.0.1:8188"), &[]),
            provider("cloud", true, None, &[]),
        ],
        models: models(installed, false),
    }
}

/// The screen is open on the avatar "a1" and the engine said what it has.
fn opened(installed: bool) -> State {
    let mut state = replica(false);
    // The engine reports a build for the avatar, as one that makes faces does.
    let mut avatar = crate::testing::avatar("a1", "Ada");
    avatar.build = serde_json::from_value(json!({"state": "none"})).ok();
    state.avatars.record_avatar(avatar);
    state.open_avatar_settings("w", &choices());
    state.edit_avatar_settings(&choices(), |sheet, _| sheet.draft.avatar_id = "a1".into());
    says(&mut state, what_it_has(installed));
    state
}

/// The person picks an image service, as the row of the screen does it.
fn pick(state: &mut State, id: &str) {
    state.edit_avatar_settings(&choices(), |sheet, _| sheet.face.choose(id));
}

/// The engine answers the screen.
fn says(state: &mut State, event: Event) {
    state.apply(crate::Event::Avatar(event));
}

/// The engine tells that one of the three models is there.
fn one_of_three_installed(state: &mut State) {
    state.apply(crate::Event::Notification {
        name: EventName::AvatarModelsProgress,
        params: json!({"stage": "face-detector", "done": 1, "total": 3}),
    });
}

#[test]
fn opening_the_screen_reads_what_making_a_face_needs() {
    let mut state = replica(false);
    let effects = state.open_avatar_settings("w", &choices());
    assert!(sent(&effects).contains(&&AvatarCommand::LoadFace));
}

#[test]
fn the_models_come_first_and_their_install_is_followed_through_the_engines_events() {
    let mut state = opened(false);
    let face = state.avatar_face_state().unwrap();
    assert_eq!(face.action, FaceAction::InstallModels);
    assert!(face.caption.ends_with("They are about 29 MB."));
    let effects = state.avatar_face_perform();
    assert_eq!(sent(&effects), [&AvatarCommand::InstallModels]);
    assert!(sheet(&state).face.busy);
    // The call is answered, and the engine tells the steps and the end.
    says(&mut state, Event::ModelsInstalling(models(false, true)));
    assert!(!sheet(&state).face.busy);
    one_of_three_installed(&mut state);
    let face = state.avatar_face_state().unwrap();
    assert_eq!(face.caption, "Installing the face models (1 of 3)");
    assert_eq!(face.progress, Some((1, 3)));
    state.apply(crate::Event::Notification {
        name: EventName::AvatarModelsChanged,
        params: json!({"models": [{"id": "face-detector", "installed": true}], "installing": false}),
    });
    let face = state.avatar_face_state().unwrap();
    assert_eq!(
        (face.action, face.button),
        (FaceAction::MakeFace, Some("Make the face"))
    );
}

#[test]
fn the_face_is_made_with_the_chosen_provider_and_only_a_changed_address_is_sent() {
    let mut state = opened(true);
    let effects = state.avatar_face_perform();
    assert_eq!(
        sent(&effects),
        [&AvatarCommand::MakeFace {
            avatar_id: "a1".into(),
            provider_id: "local".into(),
            endpoint: None,
            model: None,
        }]
    );
    // One call at a time; the answer says the build runs.
    assert!(state.avatar_face_perform().is_empty());
    let mut building = crate::testing::avatar("a1", "Ada");
    building.build = serde_json::from_value(json!({"state": "building"})).ok();
    says(&mut state, Event::FaceStarted(building));
    assert_eq!(
        state.avatar_face_state().unwrap().caption,
        "Making the face"
    );
    // A failed build is tried again, with what the person wrote under "Advanced".
    let mut failed = crate::testing::avatar("a1", "Ada");
    failed.build = serde_json::from_value(json!({"state": "failed", "failure": "no_face"})).ok();
    state.avatars.record_avatar(failed);
    state.edit_avatar_settings(&choices(), |sheet, _| {
        sheet.face.endpoint = "http://192.168.0.5:8188".into();
    });
    let face = state.avatar_face_state().unwrap();
    assert_eq!(face.button, Some("Try again"));
    let effects = state.avatar_face_perform();
    assert!(matches!(
        sent(&effects)[..],
        [AvatarCommand::MakeFace { endpoint: Some(address), .. }] if address == "http://192.168.0.5:8188"
    ));
}

#[test]
fn a_key_is_sent_once_for_its_address_and_nothing_of_it_stays() {
    let mut state = opened(true);
    pick(&mut state, "cloud");
    assert!(!state.avatar_face_has_key());
    assert!(!state.avatar_face_state().unwrap().enabled);
    state.edit_avatar_settings(&choices(), |sheet, _| {
        sheet.face.endpoint = "https://images.example.com/v1".into();
    });
    assert!(state.avatar_face_save_key("   ".into()).is_empty());
    let effects = state.avatar_face_save_key("sk-not-a-real-key".into());
    let [
        AvatarCommand::SetKey {
            provider_id,
            endpoint,
            key,
        },
    ] = sent(&effects)[..]
    else {
        panic!("the key is sent");
    };
    assert_eq!(provider_id, "cloud");
    assert_eq!(endpoint.as_deref(), Some("https://images.example.com/v1"));
    assert_eq!(key.expose(), "sk-not-a-real-key");
    // Nothing prints it, whatever logs the command.
    assert!(!format!("{effects:?}").contains("sk-not-a-real-key"));
    // The engine's answer is the provider with its key set for that address.
    says(
        &mut state,
        Event::KeyChanged(provider("cloud", true, None, &["images.example.com:443"])),
    );
    assert!(state.avatar_face_has_key());
    assert!(state.avatar_face_state().unwrap().enabled);
    assert!(!format!("{:?}", sheet(&state)).contains("sk-not-a-real-key"));
    let effects = state.avatar_face_clear_key();
    assert!(matches!(
        sent(&effects)[..],
        [AvatarCommand::ClearKey { .. }]
    ));
}

#[test]
fn a_call_that_fails_says_why_and_a_read_an_old_engine_cannot_answer_says_nothing() {
    let mut state = opened(true);
    pick(&mut state, "cloud");
    state.avatar_face_save_key("sk-bad".into());
    let refusal = Refusal {
        kind: None,
        message: "The key cannot be used".into(),
    };
    says(
        &mut state,
        Event::Failed {
            step: Step::Key,
            refusal: refusal.clone(),
        },
    );
    assert_eq!(
        sheet(&state).face.failure.as_deref(),
        Some("The key cannot be used")
    );
    assert!(!sheet(&state).face.busy);
    says(
        &mut state,
        Event::Failed {
            step: Step::Face,
            refusal,
        },
    );
    assert_eq!(
        sheet(&state).face.failure.as_deref(),
        Some("The key cannot be used")
    );
    // Choosing another provider forgets the failure and the address typed for the other.
    pick(&mut state, "local");
    assert_eq!(sheet(&state).face.failure, None);
}

#[test]
fn picking_another_service_empties_the_key_field_and_a_service_that_left_resets_the_address() {
    let mut state = opened(true);
    pick(&mut state, "cloud");
    // The field is drawn for the service now in use; a key typed there is for it.
    assert!(state.avatar_face_key_field_stale());
    assert!(!state.avatar_face_key_field_stale());
    pick(&mut state, "local");
    assert!(
        state.avatar_face_key_field_stale(),
        "a key typed for one service is never stored under another"
    );
    // A service the person picked is not in the catalogue any more: what was typed for it goes.
    pick(&mut state, "cloud");
    state.edit_avatar_settings(&choices(), |sheet, _| {
        sheet.face.endpoint = "https://images.example.com/v1".into();
        sheet.face.model = "gpt-image".into();
    });
    says(
        &mut state,
        Event::FaceRead {
            providers: vec![provider("local", false, Some("http://127.0.0.1:8188"), &[])],
            models: models(true, false),
        },
    );
    let face = &sheet(&state).face;
    assert_eq!(
        (
            face.provider.as_deref(),
            face.endpoint.as_str(),
            face.model.as_str()
        ),
        (None, "", "")
    );
    assert_eq!(
        state
            .avatar_face_provider()
            .map(|provider| provider.id.as_str()),
        Some("local")
    );
}

#[test]
fn empty_models_with_a_failure_is_not_installed_and_offers_no_build() {
    let mut state = opened(true);
    state.apply(crate::Event::Notification {
        name: EventName::AvatarModelsChanged,
        params: json!({"models": [], "installing": false, "failure": "build_program_missing"}),
    });
    let face = state.avatar_face_state().unwrap();
    assert_eq!(
        face.caption,
        crate::avatar_build::failure_text("build_program_missing")
    );
    assert!(!matches!(
        face.action,
        FaceAction::MakeFace | FaceAction::TryAgain
    ));
}

#[test]
fn removing_the_key_at_the_default_address_sends_that_address() {
    let mut state = opened(true);
    let default_endpoint = "https://images.example.com/v1";
    says(
        &mut state,
        Event::FaceRead {
            providers: vec![provider(
                "cloud",
                true,
                Some(default_endpoint),
                &["images.example.com:443", "custom.example.com:443"],
            )],
            models: models(true, false),
        },
    );
    assert!(state.avatar_face_has_key());
    let effects = state.avatar_face_clear_key();
    assert!(matches!(
        sent(&effects)[..],
        [AvatarCommand::ClearKey { endpoint: Some(address), .. }] if address == default_endpoint
    ));
}

#[test]
fn reconnecting_clears_running_model_install_and_reloads_face_state_while_sheet_is_open() {
    let mut state = opened(false);
    state.avatar_face_perform();
    says(&mut state, Event::ModelsInstalling(models(false, true)));
    one_of_three_installed(&mut state);
    assert_eq!(state.avatar_face_state().unwrap().progress, Some((1, 3)));

    state.apply(crate::Event::Disconnected("gone".into()));
    let face = state.avatar_face_state().unwrap();
    assert_eq!(face.action, FaceAction::InstallModels);
    assert!(face.enabled);
    assert_eq!(face.progress, None);

    let snapshot = crate::Snapshot {
        workspaces: vec![crate::testing::workspace("w")],
        ..crate::Snapshot::default()
    };
    let effects = state.apply(crate::Event::Connected(snapshot.clone()));
    assert!(sent(&effects).contains(&&AvatarCommand::LoadFace));

    state.close_avatar_settings();
    let effects = state.apply(crate::Event::Connected(snapshot));
    assert!(!sent(&effects).contains(&&AvatarCommand::LoadFace));
}

#[test]
fn a_late_face_read_does_not_overwrite_a_saved_key_or_unlock_an_in_flight_call() {
    let mut state = opened(true);
    // Reopen the sheet: providers are already known while a new LoadFace is in flight.
    state.open_avatar_settings("w", &choices());
    state.edit_avatar_settings(&choices(), |sheet, _| sheet.draft.avatar_id = "a1".into());
    pick(&mut state, "cloud");
    state.edit_avatar_settings(&choices(), |sheet, _| {
        sheet.face.endpoint = "https://images.example.com/v1".into();
    });
    assert!(!state.avatar_face_save_key("sk-fresh".into()).is_empty());
    assert!(sheet(&state).face.busy);
    // A failed LoadFace must not unlock the in-flight SetKey.
    says(
        &mut state,
        Event::Failed {
            step: Step::Face,
            refusal: Refusal {
                kind: None,
                message: "old read failed".into(),
            },
        },
    );
    assert!(sheet(&state).face.busy);
    says(
        &mut state,
        Event::KeyChanged(provider("cloud", true, None, &["images.example.com:443"])),
    );
    assert!(state.avatar_face_has_key());
    // The earlier LoadFace arrives with the old providers and must be ignored.
    says(&mut state, what_it_has(true));
    assert!(state.avatar_face_has_key());
}

#[test]
fn a_start_reply_arriving_after_its_terminal_event_does_not_stick_the_ui() {
    let mut state = opened(false);
    state.avatar_face_perform();
    // The install finishes before ModelsInstalling arrives.
    state.apply(crate::Event::Notification {
        name: EventName::AvatarModelsChanged,
        params: json!({"models": [{"id": "face-detector", "installed": true}], "installing": false}),
    });
    says(&mut state, Event::ModelsInstalling(models(false, true)));
    assert!(!sheet(&state).face.busy);
    assert_eq!(
        state.avatar_face_state().unwrap().action,
        FaceAction::MakeFace
    );

    // Now MakeFace fails fast before FaceStarted arrives.
    state.avatar_face_perform();
    let mut failed = crate::testing::avatar("a1", "Ada");
    failed.build = serde_json::from_value(json!({"state": "failed", "failure": "no_face"})).ok();
    state.apply(crate::Event::Notification {
        name: EventName::AvatarChanged,
        params: json!({"eventId": "8", "at": "2026-12-05T10:00:00Z", "avatarId": "a1",
            "avatar": failed}),
    });
    let mut building = crate::testing::avatar("a1", "Ada");
    building.build = serde_json::from_value(json!({"state": "building"})).ok();
    says(&mut state, Event::FaceStarted(building));
    assert!(!sheet(&state).face.busy);
    assert_eq!(
        state.avatar_face_state().unwrap().action,
        FaceAction::TryAgain
    );
}
