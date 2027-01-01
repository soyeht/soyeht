//! Window-level locks while saving or uploading an avatar picture.

use super::{
    AvatarPicture, choose, choose_agent, close, escape, intake_working, is_saving, shown,
    sync_fields, tests::start_save,
};
use crate::workbench::{Workbench, machines::testing};
use soyeht_client::{Event, avatar_settings::Command as AvatarCommand};

fn persona_of(this: &Workbench) -> &str {
    &this.state.avatar_settings().unwrap().draft.persona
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
