//! Save revisions, late replies, and edit guards while a save or picture upload is in flight.

use super::tests::{assigned_by_save, binding, can_save, choices, edit, png, replica, sent, sheet};
use super::*;
use crate::{State, testing::avatar};
use serde_json::json;
use soyeht_protocol::ErrorKind;

/// The engine's refusal of `assignment` because the binding changed elsewhere.
pub(super) fn refused_as_stale(assignment: commands::Assignment) -> Event {
    Command::Assign(Box::new(assignment)).failure(&crate::Error::Remote(
        soyeht_protocol::RpcError {
            code: -32000,
            message: "stale".to_owned(),
            data: soyeht_protocol::ErrorData {
                kind: ErrorKind::StaleVersion,
                detail: None,
                retry_after_sec: None,
                move_reason: None,
                side: None,
            },
        },
    ))
}

/// The answer to `avatar.list` with this one binding.
pub(super) fn listed(binding: soyeht_protocol::AvatarBinding) -> crate::Event {
    crate::Event::Avatars(
        serde_json::from_value(json!({
            "avatars": [avatar("a1", "Ada"), avatar("a2", "Bo")],
            "bindings": [binding],
        }))
        .unwrap(),
    )
}

/// The name that a save sends after the settings is refused for `avatar_id`.
pub(super) fn rename_fails(state: &mut State, avatar_id: &str) {
    let rename = Command::Rename {
        avatar_id: avatar_id.into(),
        name: "Ada Lovelace".into(),
    };
    let failed = rename.failure(&crate::Error::Disconnected);
    state.apply(crate::Event::Avatar(failed));
}

#[test]
fn save_sends_the_revision_the_sheet_opened_on_after_a_concurrent_remote_update() {
    let mut state = replica(true);
    state.open_avatar_settings("w", &choices());
    let mut remote = binding("4", "Be brief.");
    remote.avatar_id = "a2".to_owned();
    state.apply(listed(remote));
    edit(&mut state, |sheet, facts| {
        sheet.set_name("Ada Lovelace", facts);
        sheet.draft.persona = "Be warm.".to_owned();
    });
    let first = assigned_by_save(&mut state);
    assert_eq!(first.base_revision, "3");

    let stale = refused_as_stale(first);
    state.apply(crate::Event::Avatar(stale));
    assert_eq!(sheet(&state).draft.avatar_id, "a2");
    assert_eq!(sheet(&state).draft.persona, "Be warm.");

    // The name typed was the other avatar's.
    edit(&mut state, |sheet, facts| {
        sheet.set_name("Ada Lovelace", facts)
    });
    let merged = assigned_by_save(&mut state);
    assert_eq!(merged.base_revision, "4");
    assert_eq!(merged.avatar_id, "a2");
    assert_eq!(merged.persona, "Be warm.");

    // The settings were saved and the name was not: the next Save sends the new revision.
    let mut saved = binding("5", "Be warm.");
    saved.avatar_id = "a2".to_owned();
    state.apply(crate::Event::Avatar(Event::Assigned(saved)));
    rename_fails(&mut state, "a2");
    assert_eq!(assigned_by_save(&mut state).base_revision, "5");
}

#[test]
fn late_assigned_or_created_replies_do_not_close_or_corrupt_an_idle_sheet() {
    let mut state = replica(true);
    state.open_avatar_settings("w", &choices());
    edit(&mut state, |sheet, facts| {
        sheet.set_name("Half typed", facts);
        sheet.draft.persona = "Draft.".to_owned();
    });
    let effects = state.apply(crate::Event::Avatar(Event::Assigned(binding("4", "Old."))));
    assert!(sent(&effects).is_empty());
    assert_eq!(sheet(&state).draft.persona, "Draft.");
    assert_eq!(
        sheet(&state).draft.edited_name.as_deref(),
        Some("Half typed")
    );

    state.apply(crate::Event::Avatar(Event::Created(avatar("a3", "Late"))));
    assert_eq!(
        state.avatars.avatar("a3").map(|a| a.name.as_str()),
        Some("Late")
    );
    assert_eq!(sheet(&state).draft.avatar_id, "a1");
    assert_eq!(
        sheet(&state).draft.edited_name.as_deref(),
        Some("Half typed")
    );
}

#[test]
fn edits_and_uploads_are_ignored_while_saving_and_allowed_after_failure_or_disconnect() {
    let mut state = replica(true);
    state.open_avatar_settings("w", &choices());
    state.avatar_picture_chosen(AvatarPicture::prepare(&png(8, 8)), "new");
    edit(&mut state, |sheet, _| {
        sheet.draft.persona = "Mine.".to_owned();
    });
    let assignment = assigned_by_save(&mut state);
    assert!(sheet(&state).is_saving());

    edit(&mut state, |sheet, facts| {
        sheet.set_name("Ignored", facts);
        sheet.select(&avatar("a2", "Bo"), &choices());
        sheet.use_suggested_persona();
    });
    assert!(state.choose_avatar_harness("old").is_empty());
    assert!(state.add_avatar_picture().is_empty());
    assert_eq!(sheet(&state).draft.avatar_id, "a1");
    assert_eq!(sheet(&state).draft.edited_name, None);
    assert_eq!(sheet(&state).draft.harness, "claude");
    assert_eq!(sheet(&state).draft.persona, "Mine.");

    // A failed save unlocks the sheet for editing and saving again.
    let failed = Command::Assign(Box::new(assignment)).failure(&crate::Error::Disconnected);
    state.apply(crate::Event::Avatar(failed));
    assert!(!sheet(&state).is_saving() && can_save(&state));
    edit(&mut state, |sheet, facts| sheet.set_name("Renamed", facts));
    assert_eq!(sheet(&state).draft.edited_name.as_deref(), Some("Renamed"));

    // A connection drop during save also unlocks the sheet.
    assigned_by_save(&mut state);
    assert!(sheet(&state).is_saving());
    state.apply(crate::Event::Disconnected("gone".into()));
    assert!(!sheet(&state).is_saving());
    edit(&mut state, |sheet, _| {
        sheet.draft.persona = "After drop.".to_owned();
    });
    assert_eq!(sheet(&state).draft.persona, "After drop.");
}
