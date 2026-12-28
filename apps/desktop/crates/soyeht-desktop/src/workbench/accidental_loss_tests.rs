//! Guards against accidental loss: double-click confirmation, Escape drafts, queue removal,
//! and pane-close naming.

use super::machines::testing::{self, typed};
use crate::{
    avatar_settings_ui::{self, Choice},
    cloud_form,
    open_menu::Menu,
    prefs::Section,
    tasks_ui::NewChoice,
    voice_models::VoiceModels,
};
use gpui::TestAppContext;
use serde_json::json;
use soyeht_client::{Command, Event, pane_close::Closing};
use soyeht_protocol::{EventName, PromptItem};

#[gpui::test]
fn double_click_never_confirms_discard_skill_delete_or_cloud_actions(cx: &mut TestAppContext) {
    let dir = std::env::temp_dir().join(format!("soyeht-lossfix-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    testing::window(cx, false).update(cx, |this, cx| {
        let mut snap = testing::snapshot("editor");
        let file = json!({"fileId": "f", "paneId": "t", "workspaceId": "w", "path": "a.rs",
            "language": "rust", "revision": "1", "diskRevision": "1", "lineCount": 1,
            "byteCount": "2", "dirty": false, "conflicted": false, "watching": true});
        snap.files = vec![typed(file.clone())];
        let init = vec![Event::Connected(snap), testing::page_of_ab(file)];
        testing::tell(this, init, cx);
        this.state.editors.insert("t", "x");
        let failed = crate::writing_flow::tests::refused_write();
        testing::tell(this, vec![failed], cx);
        this.ask_to_discard_refused("t", cx);
        this.discard_refused_text("t", 2, cx);
        assert!(this.asks_to_discard("t"));
        this.discard_refused_text("t", 0, cx);
        assert!(!this.asks_to_discard("t"));
        let before = this.sent.len();
        this.delete_skill("review", 1, cx);
        this.delete_skill("review", 2, cx);
        assert_eq!(this.prefs.skill_to_delete.as_deref(), Some("review"));
        assert_eq!(this.sent.len(), before);
        this.delete_skill("review", 0, cx);
        assert!(matches!(this.sent[before], Command::DeleteSkill { .. }));
        let models = VoiceModels::over(&dir, this.avatar_wake());
        let form = crate::cloud_providers::stub_form("https://api.example.com/v1");
        models.cloud.add(&form).unwrap();
        let id = models.cloud.rows()[0].id.clone();
        this.voice_models = Some(models.clone());
        cloud_form::clear_key(this, &id, 1, cx);
        cloud_form::clear_key(this, &id, 2, cx);
        assert!(models.cloud.rows()[0].has_key);
        cloud_form::clear_key(this, &id, 0, cx);
        assert!(!models.cloud.rows()[0].has_key);
        cloud_form::remove(this, &id, 1, cx);
        cloud_form::remove(this, &id, 2, cx);
        assert_eq!(models.cloud.rows().len(), 1);
        cloud_form::remove(this, &id, 1, cx);
        assert!(models.cloud.rows().is_empty());
    });
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui::test]
fn escape_keeps_a_new_task_until_its_workspace_closes(cx: &mut TestAppContext) {
    testing::agent_window(cx).update(cx, |this, cx| {
        this.open_new_task(cx);
        let title = this.tasks_ui.form.as_ref().unwrap().title.clone();
        title.update(cx, |f, cx| f.replace("Fix", cx));
        this.edit_new_task(cx, |form| form.choice = Some(NewChoice::Priority));
        this.escape_new_task(cx);
        let none = this.tasks_ui.form.as_ref().unwrap().choice.is_none();
        assert!(this.tasks_ui.form_shown() && none);
        this.escape_new_task(cx);
        assert!(!this.tasks_ui.form_shown() && this.tasks_ui.form.is_some());
        this.open_new_task(cx);
        assert!(this.tasks_ui.form_shown() && title.read(cx).draft().text() == "Fix");
        // The form of another workspace takes its place, and it comes back with its workspace.
        this.tasks_ui.turn_to(&Some("other".to_owned()));
        assert!(this.tasks_ui.form.is_none());
        this.open_new_task(cx);
        assert_eq!(this.tasks_ui.form.as_ref().unwrap().title, title);
        let params = json!({"eventId": "1", "at": "now", "workspaceId": "w"});
        let name = EventName::WorkspaceClosed;
        testing::tell(this, vec![Event::Notification { name, params }], cx);
        assert!(this.tasks_ui.form.is_none());
    });
}

#[gpui::test]
fn escape_keeps_a_new_skill(cx: &mut TestAppContext) {
    testing::agent_window(cx).update(cx, |this, cx| {
        this.toggle_menu(Menu::Settings, cx);
        this.select_section(Section::Skills, cx);
        this.begin_skill(cx);
        let name = this.prefs.skill_form.as_ref().unwrap().name.clone();
        name.update(cx, |f, cx| f.replace("review", cx));
        this.escape_skill(cx);
        assert!(!this.prefs.skill_form_shown() && this.prefs.skill_form.is_some());
        this.begin_skill(cx);
        assert!(this.prefs.skill_form_shown() && name.read(cx).draft().text() == "review");
        this.cancel_skill(cx);
        assert!(this.prefs.skill_form.is_none());
    });
}

#[gpui::test]
fn escape_keeps_the_prompt_of_a_new_agent(cx: &mut TestAppContext) {
    testing::agent_window(cx).update(cx, |this, cx| {
        this.open_start(cx);
        let field = this.start.as_ref().unwrap().field.clone();
        field.update(cx, |f, cx| f.replace("hello", cx));
        this.toggle_menu(Menu::StartFolder, cx);
        this.escape_start(cx);
        assert!(!this.menus.any_open() && this.start_shown());
        this.escape_start(cx);
        assert!(!this.start_shown() && this.start.is_some());
        this.open_start(cx);
        assert!(this.start_shown() && field.read(cx).draft().text() == "hello");
        this.close_start(cx);
        assert!(this.start.is_none());
    });
}

#[gpui::test]
fn escape_closes_the_form_and_not_the_zoom_behind_it(cx: &mut TestAppContext) {
    let workbench = testing::agent_window(cx);
    workbench.update(cx, |this, cx| {
        this.stage.zoom.toggle(Some("t"));
        this.stage.zoom_workspace = Some("w".to_owned());
        this.open_start(cx);
        this.field_request = Some(this.focus.clone());
    });
    let window = testing::draw(cx, &workbench);
    window.simulate_keystrokes("escape");
    workbench.update(window, |this, _| {
        assert!(!this.start_shown());
        assert!(this.stage.zoom.is_zoomed());
    });
}

#[gpui::test]
fn escape_leaves_the_avatar_sheet_one_step_at_a_time(cx: &mut TestAppContext) {
    testing::agent_window(cx).update(cx, |this, cx| {
        avatar_settings_ui::open_sheet(this, "w", cx);
        let ui = this.avatar_ui.as_mut().unwrap();
        (ui.choice, ui.uploading) = (Some(Choice::Agent), true);
        avatar_settings_ui::escape(this, cx);
        let ui = this.avatar_ui.as_ref().unwrap();
        assert!(avatar_settings_ui::shown(this) && ui.choice.is_none() && ui.uploading);
        avatar_settings_ui::escape(this, cx);
        assert!(avatar_settings_ui::shown(this) && !this.avatar_ui.as_ref().unwrap().uploading);
        avatar_settings_ui::escape(this, cx);
        assert!(!avatar_settings_ui::shown(this));
    });
}

#[gpui::test]
fn a_message_taken_out_of_the_queue_returns_to_an_empty_composer(cx: &mut TestAppContext) {
    testing::agent_window(cx).update(cx, |this, cx| {
        let item = |id: &str, text: &str| -> PromptItem {
            let v = json!({"promptId": id, "text": text, "origin": "human", "status": "queued",
                "queuedAt": "2026-12-25T00:00:00Z"});
            typed(v)
        };
        let queue = Event::Queue {
            pane_id: "t".into(),
            items: vec![item("q1", "first"), item("q2", "second")],
            paused: false,
        };
        testing::tell(this, vec![queue], cx);
        // It comes back with the engine's answer: a message that started meanwhile does not.
        this.take_back_queued("t", "q1", cx);
        let sent = this.sent.last();
        assert!(matches!(sent, Some(Command::RemoveQueued { take_back: Some(text), .. }) if text == "first"));
        let composer = this.composer_field("t", cx);
        assert!(composer.read(cx).draft().is_blank());
        composer.update(cx, |f, cx| f.replace("typing", cx));
        this.take_back_queued("t", "q2", cx);
        let sent = this.sent.last();
        assert!(matches!(sent, Some(Command::RemoveQueued { take_back: None, .. })));
    });
}

#[gpui::test]
fn the_question_before_a_close_names_the_pane(cx: &mut TestAppContext) {
    testing::agent_window(cx).update(cx, |this, cx| {
        this.request_close_pane("t", cx);
        let asked = this.panes.get("t").and_then(|ui| ui.closing.as_ref());
        assert!(matches!(asked, Some(Closing::Confirm { title, .. }) if title == "Close t?"));
    });
}
