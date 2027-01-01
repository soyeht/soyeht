//! The avatar screen of a workspace, as a sheet over the window (ADR 0166 section 3; contract 19
//! section 7): what the window keeps of it (its fields and which list is open) and what the
//! person's clicks ask of it. What it says and decides is `soyeht_client::avatar_settings`; the
//! lists of hearings and voices are the voice catalogue's (`voice_choices`), as this device has it.

use crate::{
    avatar_voice_test::VoiceTestRun,
    composer_field::{ComposerEvent, ComposerField, new_form_field, new_secret_field},
    workbench::Workbench,
};
use gpui::{AppContext, Context, Entity, Focusable, ScrollAnchor, ScrollHandle, Window, actions};
use soyeht_client::{
    avatar_settings::{
        AvatarPicture, Choices, FILE_LIMIT_BYTES, Intake, PictureFailure, Sheet, face_file,
    },
    profile,
};
use std::{collections::HashSet, path::PathBuf, sync::Arc};

actions!(soyeht, [OpenAvatarSettings]);

/// The list of choices that is open under its row: one at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Choice {
    Agent,
    Model,
    Effort,
    Language,
    Voice,
    /// The image service that makes the face.
    Provider,
}

impl Choice {
    /// Every choice, in the order the sheet keeps their scroll anchors.
    const ALL: [Choice; 6] = [
        Choice::Agent,
        Choice::Model,
        Choice::Effort,
        Choice::Language,
        Choice::Voice,
        Choice::Provider,
    ];

    /// Where the sheet keeps the scroll anchor of this choice's row.
    const fn slot(self) -> usize {
        self as usize
    }
}

/// The list of choices after `clicked` was pressed while `open` was: the same pill closes its list,
/// any other opens its own.
fn toggled(open: Option<Choice>, clicked: Choice) -> Option<Choice> {
    (open != Some(clicked)).then_some(clicked)
}

/// What the text fields held when the sheet last read them: a field is read when the person typed,
/// and written when the draft changed under it (another avatar chosen, a persona suggested).
#[derive(Default)]
struct Synced {
    name: String,
    persona: String,
    upload_name: String,
    endpoint: String,
    model: String,
}

/// What the window keeps of the open avatar screen.
pub(crate) struct AvatarSheetUi {
    pub(crate) name: Entity<ComposerField>,
    pub(crate) persona: Entity<ComposerField>,
    pub(crate) upload_name: Entity<ComposerField>,
    /// The address and model of the image service, under "Advanced", and its key. The key lives
    /// in its field until it is sent and is not part of the draft.
    pub(crate) endpoint: Entity<ComposerField>,
    pub(crate) model: Entity<ComposerField>,
    pub(crate) key: Entity<ComposerField>,
    synced: Synced,
    pub(crate) choice: Option<Choice>,
    /// The sheet's scroller.
    pub(crate) scroll: ScrollHandle,
    /// One anchor per choice, on the row that holds the pill and its list (`Choice::slot`): a list
    /// that opens under a row near the edge brings that row, not its section, into view.
    anchors: [ScrollAnchor; Choice::ALL.len()],
    /// The "Upload" form is open.
    pub(crate) uploading: bool,
    /// The avatars this device keeps a picture of, found when the sheet opened.
    pub(crate) faces: HashSet<String>,
    /// Where those pictures are kept.
    pub(crate) face_folder: Option<PathBuf>,
    /// The "Test voice" sample, while one speaks or has failed.
    pub(crate) voice_test: VoiceTestRun,
}

impl AvatarSheetUi {
    /// The anchor the row of `choice` carries: the target of the scroll when its list opens.
    pub(crate) fn anchor(&self, choice: Choice) -> ScrollAnchor {
        self.anchors[choice.slot()].clone()
    }

    /// The file that holds the picture of `avatar_id` when this device has one.
    pub(crate) fn face_of(&self, avatar_id: &str) -> Option<PathBuf> {
        let folder = self.face_folder.as_ref()?;
        self.faces
            .contains(avatar_id)
            .then(|| face_file(folder, avatar_id))
            .flatten()
    }
}

/// "Avatar of This Workspace…": the screen of the workspace in front.
pub(crate) fn open_action(
    wb: &mut Workbench,
    _: &OpenAvatarSettings,
    _: &mut Window,
    cx: &mut Context<Workbench>,
) {
    if wb.sheet_is_modal() {
        return;
    }
    if let Some(workspace_id) = wb.state.selected_workspace_id() {
        open(wb, &workspace_id, cx);
    }
}

/// The choices of hearing and voice of this device, as the last look at its models left them.
pub(crate) fn choices(wb: &Workbench) -> Arc<Choices> {
    wb.voice_models
        .as_ref()
        .map(|models| models.choices())
        .unwrap_or_default()
}

/// Opens the screen of `workspace_id`. A window with no engine has none.
pub(crate) fn open(wb: &mut Workbench, workspace_id: &str, cx: &mut Context<Workbench>) {
    wb.close_menu(cx);
    if !wb.require_connection(cx) {
        return;
    }
    open_sheet(wb, workspace_id, cx);
}

/// Draws the screen of `workspace_id` over the window, whether or not an engine answers: the
/// replay of a recorded state opens it this way.
pub(crate) fn open_sheet(wb: &mut Workbench, workspace_id: &str, cx: &mut Context<Workbench>) {
    if let Some(models) = &wb.voice_models {
        models.refresh();
    }
    let effects = wb.state.open_avatar_settings(workspace_id, &choices(wb));
    wb.run_effects(effects);
    let ui = sheet_ui(wb, cx);
    // The name field is drawn only once an avatar is chosen. Until then the window holds the
    // keyboard, so that Escape reaches its key handler: a field that is not drawn has no keys.
    let choices = choices(wb);
    let name_drawn = wb
        .state
        .avatar_settings()
        .is_some_and(|sheet| sheet.selected(&wb.state.avatar_facts(&choices)).is_some());
    wb.field_request = Some(if name_drawn {
        ui.name.focus_handle(cx)
    } else {
        wb.focus.clone()
    });
    wb.avatar_ui = Some(ui);
    find_faces(wb, cx);
    cx.notify();
}

fn sheet_ui(wb: &Workbench, cx: &mut Context<Workbench>) -> AvatarSheetUi {
    let palette = wb.theme.palette();
    let field = |cx: &mut Context<Workbench>, multiline: bool| {
        let field = new_form_field(palette, cx);
        watch(cx, &field, multiline);
        field
    };
    fn watch(cx: &mut Context<Workbench>, field: &Entity<ComposerField>, multiline: bool) {
        cx.subscribe(
            field,
            move |this, field, event: &ComposerEvent, cx| match event {
                // Return adds a line to the persona, and ends the name where the person is.
                ComposerEvent::Submit if multiline => {
                    field.update(cx, |field, cx| field.insert("\n", cx));
                }
                ComposerEvent::Submit | ComposerEvent::Attach => {}
                ComposerEvent::Dismiss => escape(this, cx),
            },
        )
        .detach();
    }
    let key = new_secret_field(palette, cx);
    watch(cx, &key, false);
    let scroll = ScrollHandle::new();
    AvatarSheetUi {
        name: field(cx, false),
        persona: field(cx, true),
        upload_name: field(cx, false),
        endpoint: field(cx, false),
        model: field(cx, false),
        key,
        synced: Synced::default(),
        choice: None,
        anchors: Choice::ALL.map(|_| ScrollAnchor::for_handle(scroll.clone())),
        scroll,
        uploading: false,
        faces: HashSet::new(),
        face_folder: faces_folder(),
        voice_test: VoiceTestRun::default(),
    }
}

/// Where this device keeps the pictures of its avatars, when the profile has a data directory.
pub(crate) fn faces_folder() -> Option<PathBuf> {
    match profile::data_directory_of_profile() {
        Ok(folder) => Some(folder),
        Err(error) => {
            soyeht_platform::log::failure("avatar.faces_folder", &error);
            None
        }
    }
}

/// Looks, off the window's thread, for the pictures this device keeps.
fn find_faces(wb: &mut Workbench, cx: &mut Context<Workbench>) {
    wb.stage.forget_faces();
    let Some(folder) = wb.avatar_ui.as_ref().and_then(|ui| ui.face_folder.clone()) else {
        return;
    };
    let library = Choices::default();
    let ids: Vec<String> = wb
        .state
        .avatar_facts(&library)
        .avatars
        .iter()
        .map(|avatar| avatar.avatar_id.clone())
        .collect();
    let found = cx.background_spawn(async move {
        ids.into_iter()
            .filter(|id| face_file(&folder, id).is_some_and(|file| file.is_file()))
            .collect::<HashSet<String>>()
    });
    cx.spawn(async move |this, cx| {
        let faces = found.await;
        // Once the window is gone there is nothing to show them in.
        this.update(cx, |this, cx| {
            if let Some(ui) = this.avatar_ui.as_mut() {
                ui.faces.extend(faces);
            }
            cx.notify();
        })
    })
    .detach();
}

fn is_saving(wb: &Workbench) -> bool {
    wb.state.avatar_settings().is_some_and(Sheet::is_saving)
}

fn intake_working(wb: &Workbench) -> bool {
    wb.state
        .avatar_settings()
        .is_some_and(|sheet| sheet.intake.working)
}

/// Escape closes an open choice or the upload form first, else the sheet.
pub(crate) fn escape(wb: &mut Workbench, cx: &mut Context<Workbench>) {
    if let Some(ui) = wb.avatar_ui.as_mut()
        && ui.choice.take().is_some()
    {
        cx.notify();
        return;
    }
    if is_saving(wb) {
        return;
    }
    let uploading = wb.avatar_ui.as_ref().is_some_and(|ui| ui.uploading)
        || wb
            .state
            .avatar_settings()
            .is_some_and(|sheet| sheet.intake.picture.is_some());
    if uploading {
        if intake_working(wb) {
            return;
        }
        if let Some(ui) = wb.avatar_ui.as_mut() {
            ui.uploading = false;
        }
        wb.state.edit_avatar_settings(&choices(wb), |sheet, _| {
            sheet.intake = Intake::default();
        });
        wb.field_request = Some(wb.focus.clone());
        cx.notify();
        return;
    }
    close(wb, cx);
}

/// Drops the sheet's fields and voice test and returns the keyboard whenever the replica has
/// closed the screen (after Save, Cancel, or a workspace going away).
pub(crate) fn settle(wb: &mut Workbench, cx: &mut Context<Workbench>) {
    if wb.state.avatar_settings().is_none() && wb.avatar_ui.take().is_some() {
        wb.field_request = None;
        wb.focus_pane_or_window(cx);
        cx.notify();
    }
}

pub(crate) fn close(wb: &mut Workbench, cx: &mut Context<Workbench>) {
    if is_saving(wb) {
        return;
    }
    wb.state.close_avatar_settings();
    settle(wb, cx);
}

/// Whether the avatar screen is the sheet in front.
pub(crate) fn shown(wb: &Workbench) -> bool {
    wb.state.avatar_settings().is_some() && wb.avatar_ui.is_some()
}

/// Whether `key` closes the screen like its Cancel button, when no field of it holds the keyboard
/// (a field closes it itself, `ComposerEvent::Dismiss`). Every other key is the field's, or nobody's.
pub(crate) fn closes_sheet(key: &str) -> bool {
    key == "escape"
}

/// Takes what the person typed into the draft, and puts into the fields what the draft changed
/// under them. Called as the sheet is drawn.
pub(crate) fn sync_fields(wb: &mut Workbench, cx: &mut Context<Workbench>) {
    let choices = choices(wb);
    let effects = wb.state.settle_avatar_settings(&choices);
    wb.run_effects(effects);
    // A key typed for one provider is never stored under another: the field is emptied when the
    // provider in use changes (with `clear`, so that undo cannot bring the key back).
    let key_stale = wb.state.avatar_face_key_field_stale();
    let Some(ui) = wb.avatar_ui.as_mut() else {
        return;
    };
    if key_stale {
        ui.key.update(cx, |field, cx| field.clear(cx));
    }
    let typed = [
        &ui.name,
        &ui.persona,
        &ui.upload_name,
        &ui.endpoint,
        &ui.model,
    ]
    .map(|field| field.read(cx).draft().text().to_owned());
    // What an empty address or model means: the entry's own, which the fields show filled in.
    let (default_endpoint, default_model) =
        wb.state
            .avatar_face_provider()
            .map_or_else(Default::default, |provider| {
                (
                    provider.endpoint.clone().unwrap_or_default(),
                    provider.model.clone().unwrap_or_default(),
                )
            });
    let mut writes: Vec<(Entity<ComposerField>, String)> = Vec::new();
    wb.state.edit_avatar_settings(&choices, |sheet, facts| {
        let saving = sheet.is_saving();
        let synced = &mut ui.synced;
        sync_text(
            &mut synced.name,
            &typed[0],
            sheet.name(facts),
            saving,
            |text| sheet.set_name(text, facts),
            |text| writes.push((ui.name.clone(), text)),
        );
        sync_text(
            &mut synced.persona,
            &typed[1],
            sheet.draft.persona.clone(),
            saving,
            |text| text.clone_into(&mut sheet.draft.persona),
            |text| writes.push((ui.persona.clone(), text)),
        );
        sync_text(
            &mut synced.upload_name,
            &typed[2],
            sheet.intake.name.clone(),
            saving || sheet.intake.working,
            |text| text.clone_into(&mut sheet.intake.name),
            |text| writes.push((ui.upload_name.clone(), text)),
        );
        let own = |text: &str, default: &str| {
            if text == default {
                String::new()
            } else {
                text.to_owned()
            }
        };
        let shown = |draft: &str, default: &str| {
            if draft.is_empty() {
                default.to_owned()
            } else {
                draft.to_owned()
            }
        };
        sync_text(
            &mut synced.endpoint,
            &typed[3],
            shown(&sheet.face.endpoint, &default_endpoint),
            saving,
            |text| sheet.face.endpoint = own(text, &default_endpoint),
            |text| writes.push((ui.endpoint.clone(), text)),
        );
        sync_text(
            &mut synced.model,
            &typed[4],
            shown(&sheet.face.model, &default_model),
            saving,
            |text| sheet.face.model = own(text, &default_model),
            |text| writes.push((ui.model.clone(), text)),
        );
    });
    for (field, text) in writes {
        field.update(cx, |field, cx| field.replace(&text, cx));
    }
}

/// The person chose Save.
pub(crate) fn save(wb: &mut Workbench, cx: &mut Context<Workbench>) {
    sync_fields(wb, cx);
    let effects = wb.state.save_avatar_settings(&choices(wb));
    wb.run_effects(effects);
    cx.notify();
}

/// The person pressed the button the face section offers.
pub(crate) fn face_perform(wb: &mut Workbench, cx: &mut Context<Workbench>) {
    sync_fields(wb, cx);
    let effects = wb.state.avatar_face_perform();
    wb.run_effects(effects);
    cx.notify();
}

/// "Save the key": the key goes in one request and the field is emptied at once.
pub(crate) fn face_save_key(wb: &mut Workbench, cx: &mut Context<Workbench>) {
    sync_fields(wb, cx);
    let Some(ui) = wb.avatar_ui.as_ref() else {
        return;
    };
    let key = ui.key.read(cx).draft().text().to_owned();
    let effects = wb.state.avatar_face_save_key(key);
    if !effects.is_empty() {
        // `clear`, not a replace by nothing: a replace is an undo step that holds the key.
        ui.key.update(cx, |field, cx| field.clear(cx));
    }
    wb.run_effects(effects);
    cx.notify();
}

pub(crate) fn face_clear_key(wb: &mut Workbench, cx: &mut Context<Workbench>) {
    sync_fields(wb, cx);
    let effects = wb.state.avatar_face_clear_key();
    wb.run_effects(effects);
    cx.notify();
}

/// "Advanced" opens or closes.
pub(crate) fn face_toggle_advanced(wb: &mut Workbench, cx: &mut Context<Workbench>) {
    wb.state.edit_avatar_settings(&choices(wb), |sheet, _| {
        sheet.face.advanced = !sheet.face.advanced
    });
    cx.notify();
}

/// The person chose another agent; its models are read when this window has not.
pub(crate) fn choose_agent(wb: &mut Workbench, id: &str, cx: &mut Context<Workbench>) {
    if is_saving(wb) {
        return;
    }
    let effects = wb.state.choose_avatar_harness(id);
    wb.run_effects(effects);
    close_choice(wb, cx);
}

/// Opens the list of `choice` under its row, or closes it when it is open. An opened list may land
/// near the bottom of what the sheet shows: the sheet scrolls to the row that holds it, so the
/// pill and its list are in view, or the row is at the top when they do not fit together.
pub(crate) fn toggle_choice(
    wb: &mut Workbench,
    choice: Choice,
    window: &mut Window,
    cx: &mut Context<Workbench>,
) {
    if is_saving(wb) {
        return;
    }
    if let Some(ui) = wb.avatar_ui.as_mut() {
        ui.choice = toggled(ui.choice, choice);
        if let Some(open) = ui.choice {
            // The anchor remembers where its row was drawn last, and a list that closes above the
            // row (another pill was open) moves it: the scroll is asked for after the frame that
            // draws the new lists, so it reads the row's place there, and a redraw follows it.
            // (`request_animation_frame` is for a view being drawn: from a click it panics.)
            let (anchor, sheet) = (ui.anchor(open), cx.entity_id());
            window.on_next_frame(move |window, cx| {
                anchor.scroll_to(window, cx);
                window.on_next_frame(move |_, cx| cx.notify(sheet));
            });
        }
    }
    cx.notify();
}

fn close_choice(wb: &mut Workbench, cx: &mut Context<Workbench>) {
    if let Some(ui) = wb.avatar_ui.as_mut() {
        ui.choice = None;
    }
    cx.notify();
}

/// Changes the draft of the open screen, and closes the list a choice was made in.
pub(crate) fn choose(
    wb: &mut Workbench,
    cx: &mut Context<Workbench>,
    choose: impl FnOnce(&mut Sheet, &Choices),
) {
    if is_saving(wb) {
        return;
    }
    let choices = choices(wb);
    wb.state
        .edit_avatar_settings(&choices, |sheet, _| choose(sheet, &choices));
    close_choice(wb, cx);
}

/// "Upload": the system's file picker; the picture is read and made ready off the window's thread.
pub(crate) fn pick_picture(wb: &mut Workbench, cx: &mut Context<Workbench>) {
    if is_saving(wb) || intake_working(wb) {
        return;
    }
    wb.pick_files(false, cx, |this, paths, cx| {
        if let Some(path) = paths.into_iter().next() {
            read_picture_of(this, path, cx);
        }
    });
}

fn read_picture_of(wb: &mut Workbench, path: PathBuf, cx: &mut Context<Workbench>) {
    if wb.state.avatar_settings().is_none() || is_saving(wb) || intake_working(wb) {
        return;
    }
    let name = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    wb.state
        .edit_avatar_settings(&Choices::default(), |sheet, _| {
            sheet.intake.working = true;
            sheet.intake.failure = None;
        });
    let read = cx.background_spawn(async move { read_picture(&path) });
    let asked_on = wb.machines.in_view().clone();
    cx.spawn(async move |this, cx| {
        let result = read.await;
        this.update(cx, |this, cx| {
            // The sheet it was read for belongs to the machine it was opened on, and Escape there
            // gives the picture up.
            let sheet = this.state.avatar_settings();
            let waits = sheet.is_some_and(|sheet| sheet.intake.working);
            if waits && this.machines.in_view() == &asked_on {
                this.state.avatar_picture_chosen(result, &name);
            }
            cx.notify();
        })
    })
    .detach();
    cx.notify();
}

/// "Add to library": the chosen picture, with the name typed.
pub(crate) fn add_picture(wb: &mut Workbench, cx: &mut Context<Workbench>) {
    sync_fields(wb, cx);
    let effects = wb.state.add_avatar_picture();
    let sent = !effects.is_empty();
    wb.run_effects(effects);
    if sent && let Some(ui) = wb.avatar_ui.as_mut() {
        ui.uploading = false;
    }
    cx.notify();
}

/// The faces of the library have changed (a picture was added): the screen looks again.
pub(crate) fn library_changed(wb: &mut Workbench, cx: &mut Context<Workbench>) {
    find_faces(wb, cx);
}

/// Reads a picture file and makes it an avatar's source picture.
fn read_picture(path: &std::path::Path) -> Result<AvatarPicture, PictureFailure> {
    let size = std::fs::metadata(path)
        .map_err(|_| PictureFailure::Unreadable)?
        .len();
    if usize::try_from(size).map_or(true, |size| size > FILE_LIMIT_BYTES) {
        return Err(PictureFailure::FileTooLarge);
    }
    let data = std::fs::read(path).map_err(|_| PictureFailure::Unreadable)?;
    AvatarPicture::prepare(&data)
}

/// One text of the screen against its field: what the person typed since the last sync goes to the
/// draft (`typed`), and what the draft says now, when it is not that, goes to the field (`write`).
fn sync_text(
    synced: &mut String,
    typed: &str,
    draft: String,
    locked: bool,
    take: impl FnOnce(&str),
    write: impl FnOnce(String),
) {
    if locked {
        if typed != draft {
            write(draft.clone());
        }
        *synced = draft;
    } else if typed != synced.as_str() {
        take(typed);
        typed.clone_into(synced);
    } else if draft != *synced {
        synced.clone_from(&draft);
        write(draft);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_person_types_goes_to_the_draft_and_what_the_draft_says_goes_to_the_field() {
        let mut synced = String::new();
        let mut taken = None;
        let mut written = None;
        // Typed: the draft takes it.
        sync_text(
            &mut synced,
            "Ada",
            String::new(),
            false,
            |text| taken = Some(text.to_owned()),
            |_| {},
        );
        assert_eq!((taken.as_deref(), synced.as_str()), (Some("Ada"), "Ada"));
        // The draft changed under the field (another avatar chosen): the field takes it.
        sync_text(
            &mut synced,
            "Ada",
            "Bo".to_owned(),
            false,
            |_| {},
            |text| written = Some(text),
        );
        assert_eq!((written.as_deref(), synced.as_str()), (Some("Bo"), "Bo"));
        // Nothing changed: nothing moves.
        let moved = std::cell::Cell::new(false);
        sync_text(
            &mut synced,
            "Bo",
            "Bo".to_owned(),
            false,
            |_| moved.set(true),
            |_| moved.set(true),
        );
        assert!(!moved.get());
        // Locked: typed text is ignored and reverted to the draft.
        let mut reverted = None;
        sync_text(
            &mut synced,
            "Edited",
            "Bo".to_owned(),
            true,
            |_| moved.set(true),
            |text| reverted = Some(text),
        );
        assert!(!moved.get());
        assert_eq!((reverted.as_deref(), synced.as_str()), (Some("Bo"), "Bo"));
    }

    #[test]
    fn a_picture_file_that_is_not_there_is_unreadable() {
        let missing = std::path::Path::new("/definitely/not/here.png");
        assert_eq!(read_picture(missing), Err(PictureFailure::Unreadable));
    }

    #[test]
    fn only_escape_closes_the_avatar_screen_from_outside_its_fields() {
        assert!(closes_sheet("escape"));
        for key in ["enter", "tab", "backspace", "a", "left", "space"] {
            assert!(!closes_sheet(key), "{key}");
        }
    }

    /// A list opens under its row and the sheet scrolls to that row, not to its section: the
    /// Voice and Language rows are the last of their sections, below the provider cards, so a scroll
    /// to the section would leave the pill and its list below the fold. Each choice has its own
    /// anchor slot (two rows sharing one would scroll to whichever was drawn last), and pressing a
    /// pill scrolls to the pill that was pressed.
    #[test]
    fn the_scroll_goes_to_the_row_of_the_choice_that_was_pressed() {
        let slots: HashSet<usize> = Choice::ALL.into_iter().map(Choice::slot).collect();
        assert_eq!(slots.len(), Choice::ALL.len());
        for (place, choice) in Choice::ALL.into_iter().enumerate() {
            assert_eq!(choice.slot(), place, "{choice:?}");
        }
        for open in [None, Some(Choice::Agent), Some(Choice::Voice)] {
            for clicked in Choice::ALL {
                let after = toggled(open, clicked);
                if open == Some(clicked) {
                    assert_eq!(after, None, "{clicked:?} closes its own list");
                } else {
                    assert_eq!(after, Some(clicked), "{clicked:?} opens its list");
                }
            }
        }
    }

    pub(super) fn start_save(
        this: &mut Workbench,
        cx: &mut Context<Workbench>,
    ) -> Entity<ComposerField> {
        use crate::workbench::machines::testing;
        use soyeht_client::Event;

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
    fn closing_or_saving_the_avatar_sheet_drops_ui_and_returns_focus(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::workbench::machines::testing;
        use soyeht_client::{Event, avatar_settings::Event as AvatarEvent};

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
}

#[cfg(test)]
mod lock_tests;
