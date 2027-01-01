//! Window-level locks while saving or uploading an avatar picture.

use super::{
    AvatarPicture, choices, choose, choose_agent, close, escape, intake_working, is_saving,
    open_sheet, read_picture_of, shown, sync_fields,
};
use crate::{
    composer_field::ComposerField,
    workbench::{Workbench, machines::testing},
};
use gpui::{Context, Entity};
use soyeht_client::{
    Event,
    avatar_settings::{Choices, Command as AvatarCommand, Event as AvatarEvent},
};

const TINY_PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53,
    0xDE, 0x00, 0x00, 0x00, 0x0C, 0x49, 0x44, 0x41, 0x54, 0x08, 0xD7, 0x63, 0xF8, 0xCF, 0xC0, 0x00,
    0x00, 0x03, 0x01, 0x01, 0x00, 0x18, 0xDD, 0x8D, 0xB0, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E,
    0x44, 0xAE, 0x42, 0x60, 0x82,
];

fn persona_of(this: &Workbench) -> &str {
    &this.state.avatar_settings().unwrap().draft.persona
}

fn start_save(this: &mut Workbench, cx: &mut Context<Workbench>) -> Entity<ComposerField> {
    let avatars = testing::typed(serde_json::json!({
        "avatars": [{"avatarId": "a1", "name": "Ada", "kind": "uploaded",
            "sourceHash": "h1", "createdAt": "2026-01-01T00:00:00Z"}],
        "bindings": [{
            "workspaceId": "w", "avatarId": "a1", "harness": "claude",
            "persona": "Brief.", "revision": "1"
        }]
    }));
    let harness: soyeht_protocol::HarnessInfo = testing::typed(serde_json::json!({
        "id": "claude", "name": "claude", "available": true,
        "capabilities": [], "options": [], "authMethods": []
    }));
    let snapshot = soyeht_client::Snapshot {
        workspaces: this.state.workspaces().to_vec(),
        panes: this.state.panes().to_vec(),
        ..Default::default()
    };
    this.state = soyeht_client::State::default();
    this.state.apply(Event::Connected(snapshot));
    this.state.apply(Event::Harnesses(vec![harness], None));
    this.state.apply(Event::Avatars(avatars));
    open_sheet(this, "w", cx);
    sync_fields(this, cx);
    let persona = this.avatar_ui.as_ref().unwrap().persona.clone();
    persona.update(cx, |field, cx| field.replace("Mine.", cx));
    sync_fields(this, cx);
    let effects = this.state.save_avatar_settings(&choices(this));
    assert!(!effects.is_empty());
    persona
}

#[gpui::test]
fn closing_or_saving_the_avatar_sheet_drops_ui_and_returns_focus(cx: &mut gpui::TestAppContext) {
    let workbench = testing::agent_window(cx);
    workbench.update(cx, |this, cx| {
        open_sheet(this, "w", cx);
        close(this, cx);
        assert!(this.avatar_ui.is_none());
        assert_eq!(this.focus_request.as_deref(), Some("t"));

        start_save(this, cx);
        this.focus_request = None;
        let binding = testing::typed(serde_json::json!({
            "workspaceId": "w", "avatarId": "a1", "harness": "claude",
            "persona": "Mine.", "revision": "2"
        }));
        testing::tell(
            this,
            vec![Event::Avatar(AvatarEvent::Assigned(binding))],
            cx,
        );
        assert!(this.avatar_ui.is_none());
        assert_eq!(this.focus_request.as_deref(), Some("t"));
    });
}

#[gpui::test]
fn saving_and_uploading_lock_close_escape_and_draft_edits_until_done(
    cx: &mut gpui::TestAppContext,
) {
    let workbench = testing::agent_window(cx);
    workbench.update(cx, |this, cx| {
        let persona = start_save(this, cx);
        assert!(is_saving(this));

        close(this, cx);
        escape(this, cx);
        assert!(shown(this));
        persona.update(cx, |field, cx| field.replace("Typed while saving.", cx));
        sync_fields(this, cx);
        assert_eq!(persona_of(this), "Mine.");
        assert_eq!(persona.read(cx).draft().text(), "Mine.");
        choose(this, cx, |sheet, _| sheet.use_suggested_persona());
        choose_agent(this, "other", cx);
        assert_eq!(persona_of(this), "Mine.");
        assert_eq!(
            this.state.avatar_settings().unwrap().draft.harness,
            "claude"
        );

        let assignment = this
            .state
            .avatar_settings()
            .unwrap()
            .draft
            .assignment("w", "1");
        let failed = AvatarCommand::Assign(Box::new(assignment))
            .failure(&soyeht_client::Error::Disconnected);
        testing::tell(this, vec![Event::Avatar(failed)], cx);
        assert!(!is_saving(this));
        persona.update(cx, |field, cx| field.replace("After fail.", cx));
        sync_fields(this, cx);
        assert_eq!(persona_of(this), "After fail.");

        let picture = AvatarPicture {
            png: vec![0],
            width: 8,
            height: 8,
        };
        this.state.avatar_picture_chosen(Ok(picture), "face");
        assert!(!this.state.add_avatar_picture().is_empty());
        assert!(intake_working(this));
        escape(this, cx);
        assert!(intake_working(this));
        assert!(
            this.state
                .avatar_settings()
                .unwrap()
                .intake
                .picture
                .is_some()
        );
        testing::tell(this, vec![Event::Disconnected("gone".into())], cx);
        assert!(!intake_working(this));
        close(this, cx);
        assert!(!shown(this));
    });
}

#[gpui::test]
fn reading_a_picture_keeps_typed_name_survives_disconnect_and_cancels_on_close(
    cx: &mut gpui::TestAppContext,
) {
    let path = std::env::temp_dir().join(format!("soyeht-pic-{}.png", std::process::id()));
    std::fs::write(&path, TINY_PNG).unwrap();
    let workbench = testing::agent_window(cx);
    workbench.update(cx, |this, cx| {
        open_sheet(this, "w", cx);
        sync_fields(this, cx);
        let upload_name = this.avatar_ui.as_ref().unwrap().upload_name.clone();
        upload_name.update(cx, |field, cx| field.replace("Ada", cx));
        read_picture_of(this, path.clone(), cx);
        sync_fields(this, cx);
        assert_eq!(this.state.avatar_settings().unwrap().intake.name, "Ada");
        assert_eq!(upload_name.read(cx).draft().text(), "Ada");
        assert!(intake_working(this));
        testing::tell(this, vec![Event::Disconnected("gone".into())], cx);
        assert!(intake_working(this));
    });
    cx.run_until_parked();
    workbench.update(cx, |this, cx| {
        let intake = &this.state.avatar_settings().unwrap().intake;
        assert!(!intake_working(this));
        assert!(intake.picture.is_some());
        assert_eq!(intake.name, "Ada");

        // Closing and reopening cancels an in-flight read so it cannot land on the new sheet.
        read_picture_of(this, path.clone(), cx);
        assert!(intake_working(this));
        close(this, cx);
        open_sheet(this, "w", cx);
        this.state
            .edit_avatar_settings(&Choices::default(), |sheet, _| {
                sheet.intake.working = true;
            });
    });
    cx.run_until_parked();
    workbench.update(cx, |this, _| {
        assert!(
            this.state
                .avatar_settings()
                .unwrap()
                .intake
                .picture
                .is_none()
        );
    });
    // ignored: best-effort cleanup of the temporary test file.
    let _ = std::fs::remove_file(&path);
}
