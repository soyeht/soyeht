//! The avatar screen's part of the replica: the sheet that is open, what the person does in it as
//! the requests to send, and what the engine answers.

use super::{Connection, Effect, State};
use crate::{
    avatar_settings::{
        AvatarPicture, Choices, Command as AvatarCommand, Event, Facts, Intake, PictureFailure,
        STALE_VERSION, Saving, Sheet, Step,
    },
    commands::Command,
    pairing::Refusal,
};
use soyeht_protocol::ErrorKind;

fn send(command: AvatarCommand) -> Effect {
    Effect::Send(Command::Avatar(command))
}

impl State {
    /// The screen of `workspace_id` opens over its binding, or over the choices a workspace with no
    /// avatar starts from. The harnesses and the models of the agent it starts with are asked for.
    pub fn open_avatar_settings(&mut self, workspace_id: &str, choices: &Choices) -> Vec<Effect> {
        let sheet = Sheet::open(
            workspace_id,
            self.avatars.binding_for(workspace_id),
            &self.harnesses,
            self.preferences.preferred_harness.as_deref(),
            choices,
        );
        let harness = sheet.draft.harness.clone();
        self.avatar_sheet = Some(sheet);
        let mut effects = vec![self.load_face()];
        if !self.harnesses_loaded {
            effects.push(Effect::LoadHarnesses);
        }
        effects.extend(self.avatar_catalogue_effect(&harness));
        effects
    }

    /// The engine of this connection offers avatars: the screen may be opened.
    pub fn avatars_offered(&self) -> bool {
        self.avatars.offered()
    }

    pub fn avatar_settings(&self) -> Option<&Sheet> {
        self.avatar_sheet.as_ref()
    }

    /// What the screen decides from, besides its own draft.
    pub fn avatar_facts<'a>(&'a self, choices: &'a Choices) -> Facts<'a> {
        Facts {
            avatars: self.avatars.library(),
            harnesses: &self.harnesses,
            choices,
            connected: self.connection == Connection::Connected,
        }
    }

    /// The screen closes with nothing changed; a picture already added stays in the library.
    pub fn close_avatar_settings(&mut self) {
        self.avatar_sheet = None;
    }

    /// Closes the avatar screen when its workspace is no longer open.
    pub(super) fn close_avatar_settings_if_missing(&mut self) {
        if self.avatar_sheet.as_ref().is_some_and(|sheet| {
            !self
                .workspaces
                .iter()
                .any(|w| w.workspace_id == sheet.workspace_id)
        }) {
            self.avatar_sheet = None;
        }
    }

    /// The connection ended: any avatar settings request in flight is lost with it.
    pub(super) fn avatar_disconnected(&mut self) {
        self.avatar_face.disconnected();
        if let Some(sheet) = self.avatar_sheet.as_mut() {
            sheet.saving = Saving::No;
            sheet.intake.working = false;
            sheet.face.busy = false;
        }
    }

    /// The connection came back: close the sheet when its workspace is gone, else read the face
    /// state again.
    pub(super) fn adopt_avatar_settings(&mut self) -> Vec<Effect> {
        self.close_avatar_settings_if_missing();
        self.avatar_sheet
            .is_some()
            .then(|| self.load_face())
            .into_iter()
            .collect()
    }

    /// Changes the screen's draft: `edit` gets the sheet and what it decides from.
    pub fn edit_avatar_settings(
        &mut self,
        choices: &Choices,
        edit: impl FnOnce(&mut Sheet, &Facts),
    ) {
        let facts = Facts {
            avatars: self.avatars.library(),
            harnesses: &self.harnesses,
            choices,
            connected: self.connection == Connection::Connected,
        };
        if let Some(sheet) = self.avatar_sheet.as_mut() {
            edit(sheet, &facts);
        }
    }

    /// What arrived after the screen opened (the agents, the hearings and voices of this device)
    /// fills in what a workspace with no avatar starts from; the models of the agent it settles on
    /// are asked for.
    pub fn settle_avatar_settings(&mut self, choices: &Choices) -> Vec<Effect> {
        let Some(sheet) = self.avatar_sheet.as_mut() else {
            return Vec::new();
        };
        let before = sheet.draft.harness.clone();
        sheet.settle_defaults(
            &self.harnesses,
            self.preferences.preferred_harness.as_deref(),
            choices,
        );
        let harness = sheet.draft.harness.clone();
        if harness == before {
            return Vec::new();
        }
        self.avatar_catalogue_effect(&harness).into_iter().collect()
    }

    /// The person chose another agent: its models are asked for when this window has not read them.
    pub fn choose_avatar_harness(&mut self, id: &str) -> Vec<Effect> {
        let Some(sheet) = self.avatar_sheet.as_mut() else {
            return Vec::new();
        };
        if sheet.is_saving() {
            return Vec::new();
        }
        sheet.draft.choose_harness(id);
        self.avatar_catalogue_effect(id).into_iter().collect()
    }

    fn avatar_catalogue_effect(&self, harness: &str) -> Option<Effect> {
        (!harness.is_empty() && !self.catalogues.contains_key(harness)).then(|| {
            Effect::Send(Command::LoadCatalogue {
                harness: harness.to_owned(),
            })
        })
    }

    /// The person chose Save: the workspace is given the avatar with everything chosen first, then
    /// the avatar is renamed when its name changed. Nothing is sent when Save is off.
    pub fn save_avatar_settings(&mut self, choices: &Choices) -> Vec<Effect> {
        let facts = self.avatar_facts(choices);
        if self
            .avatar_sheet
            .as_ref()
            .is_none_or(|sheet| !sheet.can_save(&facts))
        {
            return Vec::new();
        }
        let Some(assign) = self.assign_command() else {
            return Vec::new();
        };
        let Some(sheet) = self.avatar_sheet.as_mut() else {
            return Vec::new();
        };
        sheet.failure = None;
        sheet.saving = Saving::Assigning;
        vec![send(assign)]
    }

    /// The call that gives the workspace the avatar, naming the revision of the binding held so an
    /// older copy cannot overwrite a newer one.
    fn assign_command(&self) -> Option<AvatarCommand> {
        let sheet = self.avatar_sheet.as_ref()?;
        Some(AvatarCommand::Assign(Box::new(
            sheet.assignment(&sheet.saved_revision),
        )))
    }

    /// A picture is chosen from a file: it is read off the interface's thread and handed here.
    pub fn avatar_picture_chosen(
        &mut self,
        result: Result<AvatarPicture, PictureFailure>,
        file_name: &str,
    ) {
        if let Some(sheet) = self.avatar_sheet.as_mut() {
            sheet.picture_chosen(result, file_name);
        }
    }

    /// The person chose "Add to library": the chosen picture is sent with the name given.
    pub fn add_avatar_picture(&mut self) -> Vec<Effect> {
        let library = self.avatars.library().len();
        let Some(sheet) = self.avatar_sheet.as_mut() else {
            return Vec::new();
        };
        if sheet.is_saving() || sheet.intake.working || sheet.intake_blocker(library).is_some() {
            return Vec::new();
        }
        let Some(picture) = sheet.intake.picture.as_ref() else {
            return Vec::new();
        };
        let name = sheet.intake.name.trim().to_owned();
        let idempotency_key = match &sheet.intake.attempt {
            Some((sent_as, key)) if *sent_as == name => key.clone(),
            _ => uuid::Uuid::new_v4().to_string(),
        };
        let command = AvatarCommand::Create {
            name: name.clone(),
            picture: picture.png.clone(),
            face: sheet.intake.face.clone(),
            idempotency_key: idempotency_key.clone(),
        };
        sheet.intake.attempt = Some((name, idempotency_key));
        sheet.intake.working = true;
        sheet.intake.failure = None;
        vec![send(command)]
    }

    /// What the engine answered the screen.
    pub(super) fn avatar_event(&mut self, event: Event) -> Vec<Effect> {
        let Some(event) = self.avatar_face_event(event) else {
            return Vec::new();
        };
        match event {
            Event::Created(avatar) => {
                self.avatars.record_avatar(avatar.clone());
                if let Some(sheet) = self.avatar_sheet.as_mut()
                    && sheet.intake.working
                {
                    sheet.intake = Intake::default();
                    if !sheet.is_saving() {
                        // The picture just added is the one the workspace gets, as on the Mac.
                        sheet.draft.avatar_id.clone_from(&avatar.avatar_id);
                        sheet.draft.edited_name = None;
                    }
                }
                Vec::new()
            }
            Event::Renamed(avatar) => {
                let belongs = self.avatar_sheet.as_ref().is_some_and(|sheet| {
                    sheet.saving == Saving::Renaming && sheet.draft.avatar_id == avatar.avatar_id
                });
                self.avatars.record_renamed(avatar);
                if belongs {
                    self.avatar_sheet = None;
                }
                Vec::new()
            }
            Event::Assigned(binding) => {
                self.avatars.record_binding(binding.clone());
                if !self.avatar_sheet.as_ref().is_some_and(|sheet| {
                    sheet.workspace_id == binding.workspace_id && sheet.saving == Saving::Assigning
                }) {
                    return Vec::new();
                }
                let rename = self.avatar_sheet.as_ref().and_then(|sheet| {
                    let typed = sheet.draft.edited_name.as_deref()?.trim().to_owned();
                    let avatar = self.avatars.avatar(&sheet.draft.avatar_id)?;
                    (avatar.name != typed).then(|| AvatarCommand::Rename {
                        avatar_id: avatar.avatar_id.clone(),
                        name: typed,
                    })
                });
                if let Some(rename) = rename {
                    if let Some(sheet) = self.avatar_sheet.as_mut() {
                        let kept_name = sheet.draft.edited_name.clone();
                        let saved = crate::avatar_settings::Draft::of_binding(&binding);
                        sheet.saved = saved.clone();
                        sheet.saved_revision.clone_from(&binding.revision);
                        sheet.draft = saved;
                        sheet.draft.edited_name = kept_name;
                        sheet.has_binding = true;
                        sheet.saving = Saving::Renaming;
                    }
                    vec![send(rename)]
                } else {
                    self.avatar_sheet = None;
                    Vec::new()
                }
            }
            Event::Failed { step, refusal } => {
                if !self.avatar_face_failed(step, &refusal) {
                    return self.avatar_failed(step, &refusal);
                }
                Vec::new()
            }
            // The face section's answers are taken before (`avatar_face_event`).
            Event::FaceRead { .. }
            | Event::ModelsInstalling(_)
            | Event::KeyChanged(_)
            | Event::FaceStarted(_) => Vec::new(),
        }
    }

    fn avatar_failed(&mut self, step: Step, refusal: &Refusal) -> Vec<Effect> {
        let stale = refusal.kind == Some(ErrorKind::StaleVersion);
        let binding = self
            .avatar_sheet
            .as_ref()
            .and_then(|sheet| self.avatars.binding_for(&sheet.workspace_id))
            .cloned();
        let Some(sheet) = self.avatar_sheet.as_mut() else {
            return Vec::new();
        };
        if step == Step::Create {
            sheet.intake.working = false;
            sheet.intake.failure = Some(refusal.message.clone());
            return Vec::new();
        }
        sheet.saving = Saving::No;
        if step == Step::Rename {
            sheet.failure = Some(format!(
                "The settings were saved, but the avatar could not be renamed: {}",
                refusal.message
            ));
            return Vec::new();
        }
        if stale && step == Step::Assign {
            if let Some(binding) = &binding {
                sheet.merge_remote(binding);
            }
            sheet.stale_reload = true;
            sheet.failure = Some(STALE_VERSION.to_owned());
            self.avatars.loading();
            return vec![Effect::LoadAvatars];
        }
        sheet.failure = Some(refusal.message.clone());
        Vec::new()
    }
}
