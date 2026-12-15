//! The avatar screen of a workspace, as a sheet over the window (ADR 0166 section 3; contract 19
//! section 7): what the window keeps of it (its fields and which list is open) and what the
//! person's clicks ask of it. What it says and decides is `soyeht_client::avatar_settings`; the
//! lists of hearings and voices are the voice catalogue's (`voice_choices`), as this device has it.

use crate::{
    avatar_voice_test::VoiceTestRun,
    composer_field::{ComposerEvent, ComposerField, new_form_field, new_secret_field},
    workbench::Workbench,
};
use gpui::{AppContext, Context, Entity, Focusable, ScrollHandle, Window, actions};
use soyeht_client::{
    avatar_settings::{AvatarPicture, Choices, FILE_LIMIT_BYTES, PictureFailure, Sheet, face_file},
    profile,
};
use std::{collections::HashSet, path::PathBuf, sync::Arc};

actions!(soyeht, [OpenAvatarSettings]);

/// The sections of the avatar screen, in the order the sheet draws them. The sheet scrolls, and
/// a list that opens under a row below the fold is brought into view by the section that holds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Section {
    Picture,
    Face,
    Agent,
    Hearing,
    Voice,
    Persona,
}

impl Section {
    pub(crate) const ALL: [Section; 6] = [
        Section::Picture,
        Section::Face,
        Section::Agent,
        Section::Hearing,
        Section::Voice,
        Section::Persona,
    ];

    /// Where the sheet's scroller keeps this section among its children.
    fn index(self) -> usize {
        self as usize
    }
}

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
    /// The section that draws the list of this choice under its row.
    pub(crate) const fn section(self) -> Section {
        match self {
            Choice::Provider => Section::Face,
            Choice::Agent | Choice::Model | Choice::Effort => Section::Agent,
            Choice::Language => Section::Hearing,
            Choice::Voice => Section::Voice,
        }
    }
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
    /// The sheet's scroller. Its children are the sections, in the order of `Section::ALL`.
    pub(crate) scroll: ScrollHandle,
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
    wb.menus.close();
    if !wb.require_connection(cx) {
        return;
    }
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
                ComposerEvent::Dismiss => close(this, cx),
            },
        )
        .detach();
    }
    let key = new_secret_field(palette, cx);
    watch(cx, &key, false);
    AvatarSheetUi {
        name: field(cx, false),
        persona: field(cx, true),
        upload_name: field(cx, false),
        endpoint: field(cx, false),
        model: field(cx, false),
        key,
        synced: Synced::default(),
        choice: None,
        scroll: ScrollHandle::new(),
        uploading: false,
        faces: HashSet::new(),
        face_folder: faces_folder(),
        voice_test: VoiceTestRun::default(),
    }
}

/// Where this device keeps the pictures of its avatars, when the profile has a data directory.
fn faces_folder() -> Option<PathBuf> {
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

pub(crate) fn close(wb: &mut Workbench, cx: &mut Context<Workbench>) {
    wb.state.close_avatar_settings();
    wb.avatar_ui = None;
    wb.field_request = None;
    cx.notify();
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
        let synced = &mut ui.synced;
        sync_text(
            &mut synced.name,
            &typed[0],
            sheet.name(facts),
            |text| sheet.set_name(text, facts),
            |text| writes.push((ui.name.clone(), text)),
        );
        sync_text(
            &mut synced.persona,
            &typed[1],
            sheet.draft.persona.clone(),
            |text| text.clone_into(&mut sheet.draft.persona),
            |text| writes.push((ui.persona.clone(), text)),
        );
        sync_text(
            &mut synced.upload_name,
            &typed[2],
            sheet.intake.name.clone(),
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
            |text| sheet.face.endpoint = own(text, &default_endpoint),
            |text| writes.push((ui.endpoint.clone(), text)),
        );
        sync_text(
            &mut synced.model,
            &typed[4],
            shown(&sheet.face.model, &default_model),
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
    let effects = wb.state.choose_avatar_harness(id);
    wb.run_effects(effects);
    close_choice(wb, cx);
}

/// Opens the list of `choice` under its row, or closes it when it is open.
pub(crate) fn toggle_choice(wb: &mut Workbench, choice: Choice, cx: &mut Context<Workbench>) {
    if let Some(ui) = wb.avatar_ui.as_mut() {
        ui.choice = (ui.choice != Some(choice)).then_some(choice);
        // The list opens under its row, which may be near the bottom of what the sheet shows:
        // scroll its section into view when the sheet is next laid out, so no row is left
        // behind the edge.
        if ui.choice.is_some() {
            ui.scroll.scroll_to_item(choice.section().index());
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
    let choices = choices(wb);
    wb.state
        .edit_avatar_settings(&choices, |sheet, _| choose(sheet, &choices));
    close_choice(wb, cx);
}

/// "Upload": the system's file picker; the picture is read and made ready off the window's thread.
pub(crate) fn pick_picture(wb: &mut Workbench, cx: &mut Context<Workbench>) {
    wb.pick_files(false, cx, |this, paths, cx| {
        if let Some(path) = paths.into_iter().next() {
            read_picture_of(this, path, cx);
        }
    });
}

fn read_picture_of(wb: &mut Workbench, path: PathBuf, cx: &mut Context<Workbench>) {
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
    cx.spawn(async move |this, cx| {
        let result = read.await;
        this.update(cx, |this, cx| {
            this.state.avatar_picture_chosen(result, &name);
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
    wb.run_effects(effects);
    if let Some(ui) = wb.avatar_ui.as_mut() {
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
    take: impl FnOnce(&str),
    write: impl FnOnce(String),
) {
    if typed != synced.as_str() {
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
            |text| taken = Some(text.to_owned()),
            |_| {},
        );
        assert_eq!((taken.as_deref(), synced.as_str()), (Some("Ada"), "Ada"));
        // The draft changed under the field (another avatar chosen): the field takes it.
        sync_text(
            &mut synced,
            "Ada",
            "Bo".to_owned(),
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
            |_| moved.set(true),
            |_| moved.set(true),
        );
        assert!(!moved.get());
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

    /// The sheet scrolls, and a list opens under its row: the scroller brings the section that
    /// holds the list into view by its place among its children. A choice that named the wrong
    /// section would leave its last rows behind the edge of the sheet (the "Thinks with" list cut
    /// off its last agent), and a section the sheet draws in another order would scroll to the
    /// wrong place.
    #[test]
    fn each_list_is_brought_into_view_by_the_section_that_draws_it() {
        let drawn_in = [
            (Choice::Provider, Section::Face),
            (Choice::Agent, Section::Agent),
            (Choice::Model, Section::Agent),
            (Choice::Effort, Section::Agent),
            (Choice::Language, Section::Hearing),
            (Choice::Voice, Section::Voice),
        ];
        for (choice, section) in drawn_in {
            assert_eq!(choice.section(), section, "{choice:?}");
        }
        for (place, section) in Section::ALL.into_iter().enumerate() {
            assert_eq!(section.index(), place, "{section:?}");
        }
    }
}
