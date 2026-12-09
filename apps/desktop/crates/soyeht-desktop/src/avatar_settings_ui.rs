//! The avatar screen of a workspace, as a sheet over the window (ADR 0166 section 3; contract 19
//! section 7): what the window keeps of it (its fields and which list is open) and what the
//! person's clicks ask of it. What it says and decides is `soyeht_client::avatar_settings`; the
//! lists of hearings and voices are the voice catalogue's (`voice_choices`), as this device has it.

use crate::{
    composer_field::{ComposerEvent, ComposerField, new_form_field},
    workbench::Workbench,
};
use gpui::{AppContext, Context, Entity, Focusable, PathPromptOptions, Window, actions};
use soyeht_client::{
    avatar_settings::{AvatarPicture, Choices, FILE_LIMIT_BYTES, PictureFailure, Sheet, face_file},
    profile,
    state::problem::kind,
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
}

/// What the text fields held when the sheet last read them: a field is read when the person typed,
/// and written when the draft changed under it (another avatar chosen, a persona suggested).
#[derive(Default)]
struct Synced {
    name: String,
    persona: String,
    upload_name: String,
}

/// What the window keeps of the open avatar screen.
pub(crate) struct AvatarSheetUi {
    pub(crate) name: Entity<ComposerField>,
    pub(crate) persona: Entity<ComposerField>,
    pub(crate) upload_name: Entity<ComposerField>,
    synced: Synced,
    pub(crate) choice: Option<Choice>,
    /// The "Upload" form is open.
    pub(crate) uploading: bool,
    /// The avatars this device keeps a picture of, found when the sheet opened.
    pub(crate) faces: HashSet<String>,
    /// Where those pictures are kept.
    pub(crate) face_folder: Option<PathBuf>,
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

impl Workbench {
    /// "Avatar of This Workspace…": the screen of the workspace in front.
    pub(crate) fn open_avatar_settings_action(
        &mut self,
        _: &OpenAvatarSettings,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sheet_is_modal() {
            return;
        }
        if let Some(workspace_id) = self.state.selected_workspace_id() {
            self.open_avatar_settings(&workspace_id, cx);
        }
    }

    /// The choices of hearing and voice of this device, as the last look at its models left them.
    pub(crate) fn avatar_choices(&self) -> Arc<Choices> {
        self.voice_models
            .as_ref()
            .map(|models| models.choices())
            .unwrap_or_default()
    }

    /// Opens the screen of `workspace_id`. A window with no engine that offers avatars has none.
    pub(crate) fn open_avatar_settings(&mut self, workspace_id: &str, cx: &mut Context<Self>) {
        self.menus.close();
        if !self.require_connection(cx) {
            return;
        }
        if let Some(models) = &self.voice_models {
            models.refresh();
        }
        let choices = self.avatar_choices();
        let effects = self.state.open_avatar_settings(workspace_id, &choices);
        self.run_effects(effects);
        let ui = self.avatar_sheet_ui(cx);
        self.field_request = Some(ui.name.focus_handle(cx));
        self.avatar_ui = Some(ui);
        self.find_faces(cx);
        cx.notify();
    }

    fn avatar_sheet_ui(&self, cx: &mut Context<Self>) -> AvatarSheetUi {
        let palette = self.theme.palette();
        let field = |cx: &mut Context<Self>, multiline: bool| {
            let field = new_form_field(palette, cx);
            cx.subscribe(
                &field,
                move |this, field, event: &ComposerEvent, cx| match event {
                    // Return adds a line to the persona, and ends the name where the person is.
                    ComposerEvent::Submit if multiline => {
                        field.update(cx, |field, cx| field.insert("\n", cx));
                    }
                    ComposerEvent::Submit | ComposerEvent::Attach => {}
                    ComposerEvent::Dismiss => this.close_avatar_settings(cx),
                },
            )
            .detach();
            field
        };
        AvatarSheetUi {
            name: field(cx, false),
            persona: field(cx, true),
            upload_name: field(cx, false),
            synced: Synced::default(),
            choice: None,
            uploading: false,
            faces: HashSet::new(),
            face_folder: profile::data_directory_of_profile().ok(),
        }
    }

    /// Looks, off the window's thread, for the pictures this device keeps.
    fn find_faces(&mut self, cx: &mut Context<Self>) {
        let Some(folder) = self
            .avatar_ui
            .as_ref()
            .and_then(|ui| ui.face_folder.clone())
        else {
            return;
        };
        let ids: Vec<String> = self
            .state
            .avatar_facts(&Choices::default())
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

    pub(crate) fn close_avatar_settings(&mut self, cx: &mut Context<Self>) {
        self.state.close_avatar_settings();
        self.avatar_ui = None;
        self.field_request = None;
        cx.notify();
    }

    /// Whether the avatar screen is the sheet in front.
    pub(crate) fn avatar_settings_shown(&self) -> bool {
        self.state.avatar_settings().is_some() && self.avatar_ui.is_some()
    }

    /// Takes what the person typed into the draft, and puts into the fields what the draft changed
    /// under them. Called as the sheet is drawn.
    pub(crate) fn sync_avatar_fields(&mut self, cx: &mut Context<Self>) {
        let choices = self.avatar_choices();
        let effects = self.state.settle_avatar_settings(&choices);
        self.run_effects(effects);
        let Some(ui) = self.avatar_ui.as_mut() else {
            return;
        };
        let read = |field: &Entity<ComposerField>, cx: &mut Context<Self>| {
            field.read(cx).draft().text().to_owned()
        };
        let (typed_name, typed_persona, typed_upload) = (
            read(&ui.name, cx),
            read(&ui.persona, cx),
            read(&ui.upload_name, cx),
        );
        let mut writes: Vec<(Entity<ComposerField>, String)> = Vec::new();
        self.state.edit_avatar_settings(&choices, |sheet, facts| {
            sync_text(
                &mut ui.synced.name,
                &typed_name,
                sheet.name(facts),
                |typed| sheet.set_name(typed, facts),
                |text| writes.push((ui.name.clone(), text)),
            );
            sync_text(
                &mut ui.synced.persona,
                &typed_persona,
                sheet.draft.persona.clone(),
                |typed| typed.clone_into(&mut sheet.draft.persona),
                |text| writes.push((ui.persona.clone(), text)),
            );
            sync_text(
                &mut ui.synced.upload_name,
                &typed_upload,
                sheet.intake.name.clone(),
                |typed| typed.clone_into(&mut sheet.intake.name),
                |text| writes.push((ui.upload_name.clone(), text)),
            );
        });
        for (field, text) in writes {
            field.update(cx, |field, cx| field.replace(&text, cx));
        }
    }

    /// The person chose Save.
    pub(crate) fn save_avatar_settings(&mut self, cx: &mut Context<Self>) {
        self.sync_avatar_fields(cx);
        let choices = self.avatar_choices();
        let effects = self.state.save_avatar_settings(&choices);
        self.run_effects(effects);
        cx.notify();
    }

    /// The person chose another agent; its models are read when this window has not.
    pub(crate) fn choose_avatar_agent(&mut self, id: &str, cx: &mut Context<Self>) {
        let effects = self.state.choose_avatar_harness(id);
        self.run_effects(effects);
        self.close_avatar_choice(cx);
    }

    /// Opens the list of `choice` under its row, or closes it when it is open.
    pub(crate) fn toggle_avatar_choice(&mut self, choice: Choice, cx: &mut Context<Self>) {
        if let Some(ui) = self.avatar_ui.as_mut() {
            ui.choice = (ui.choice != Some(choice)).then_some(choice);
        }
        cx.notify();
    }

    pub(crate) fn close_avatar_choice(&mut self, cx: &mut Context<Self>) {
        if let Some(ui) = self.avatar_ui.as_mut() {
            ui.choice = None;
        }
        cx.notify();
    }

    /// Changes the draft of the open screen, and closes the list a choice was made in.
    pub(crate) fn choose_in_avatar_settings(
        &mut self,
        cx: &mut Context<Self>,
        choose: impl FnOnce(&mut Sheet, &Choices),
    ) {
        let choices = self.avatar_choices();
        self.state
            .edit_avatar_settings(&choices, |sheet, _| choose(sheet, &choices));
        self.close_avatar_choice(cx);
    }

    /// "Upload": the system's file picker; the picture is read and made ready off the window's
    /// thread.
    pub(crate) fn pick_avatar_picture(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            let outcome = picked.await;
            // Once the window is gone the update fails, and nobody waits for the answer.
            this.update(cx, |this, cx| match outcome {
                Ok(Ok(Some(paths))) => {
                    if let Some(path) = paths.into_iter().next() {
                        this.read_avatar_picture(path, cx);
                    }
                }
                Ok(Ok(None)) => {}
                Ok(Err(error)) => this.report(
                    kind::ATTACH_PICKER_FAILED,
                    format!("The file picker could not open: {error}"),
                    cx,
                ),
                // ignored: the picker was dropped before it answered: the person is told so.
                Err(_) => this.report(
                    kind::ATTACH_PICKER_CLOSED,
                    "The file picker closed without answering.".to_owned(),
                    cx,
                ),
            })
        })
        .detach();
    }

    fn read_avatar_picture(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let name = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.state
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
    pub(crate) fn add_avatar_picture(&mut self, cx: &mut Context<Self>) {
        self.sync_avatar_fields(cx);
        let effects = self.state.add_avatar_picture();
        self.run_effects(effects);
        if let Some(ui) = self.avatar_ui.as_mut() {
            ui.uploading = false;
        }
        cx.notify();
    }

    /// The faces of the library have changed (a picture was added): the screen looks again.
    pub(crate) fn avatar_library_changed(&mut self, cx: &mut Context<Self>) {
        self.find_faces(cx);
    }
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
}
