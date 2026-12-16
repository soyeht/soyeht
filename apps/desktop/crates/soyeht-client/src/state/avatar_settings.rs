//! The avatar screen's part of the replica: the sheet that is open, what the person does in it as
//! the requests to send, and what the engine answers.

use super::{Connection, Effect, State};
use crate::{
    avatar_settings::{
        AvatarPicture, Choices, Command as AvatarCommand, Event, Facts, Intake, PictureFailure,
        Saving, Sheet, Step,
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
        let mut effects = vec![send(AvatarCommand::LoadFace)];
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
        if let Some(sheet) = self.avatar_sheet.as_mut() {
            sheet.draft.choose_harness(id);
        }
        self.avatar_catalogue_effect(id).into_iter().collect()
    }

    fn avatar_catalogue_effect(&self, harness: &str) -> Option<Effect> {
        (!harness.is_empty() && !self.catalogues.contains_key(harness)).then(|| {
            Effect::Send(Command::LoadCatalogue {
                harness: harness.to_owned(),
            })
        })
    }

    /// The person chose Save: the avatar is renamed when its name changed, then the workspace is
    /// given the avatar with everything chosen. Nothing is sent when Save is off.
    pub fn save_avatar_settings(&mut self, choices: &Choices) -> Vec<Effect> {
        let facts = self.avatar_facts(choices);
        let Some(sheet) = self
            .avatar_sheet
            .as_ref()
            .filter(|sheet| sheet.can_save(&facts))
        else {
            return Vec::new();
        };
        let name = sheet.name(&facts).trim().to_owned();
        let rename = sheet
            .selected(&facts)
            .filter(|avatar| avatar.name != name)
            .map(|avatar| AvatarCommand::Rename {
                avatar_id: avatar.avatar_id.clone(),
                name,
            });
        let assign = self.assign_command();
        let Some(sheet) = self.avatar_sheet.as_mut() else {
            return Vec::new();
        };
        sheet.failure = None;
        match (rename, assign) {
            (Some(rename), _) => {
                sheet.saving = Saving::Renaming;
                vec![send(rename)]
            }
            (None, Some(assign)) => {
                sheet.saving = Saving::Assigning;
                vec![send(assign)]
            }
            (None, None) => Vec::new(),
        }
    }

    /// The call that gives the workspace the avatar, naming the revision of the binding held so an
    /// older copy cannot overwrite a newer one.
    fn assign_command(&self) -> Option<AvatarCommand> {
        let sheet = self.avatar_sheet.as_ref()?;
        let held = self.avatars.binding_for(&sheet.workspace_id);
        let revision = held.map_or("0", |binding| binding.revision.as_str());
        Some(AvatarCommand::Assign(Box::new(sheet.assignment(revision))))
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
        if sheet.intake.working || sheet.intake_blocker(library).is_some() {
            return Vec::new();
        }
        let Some(picture) = sheet.intake.picture.as_ref() else {
            return Vec::new();
        };
        let command = AvatarCommand::Create {
            name: sheet.intake.name.trim().to_owned(),
            picture: picture.png.clone(),
            face: sheet.intake.face.clone(),
        };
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
                if let Some(sheet) = self.avatar_sheet.as_mut() {
                    sheet.intake = Intake::default();
                    // The picture just added is the one the workspace gets, as on the Mac.
                    sheet.draft.avatar_id.clone_from(&avatar.avatar_id);
                    sheet.draft.edited_name = None;
                }
                Vec::new()
            }
            Event::Renamed(avatar) => {
                self.avatars.record_avatar(avatar);
                match self.assign_command() {
                    Some(assign) if self.avatar_sheet.is_some() => {
                        if let Some(sheet) = self.avatar_sheet.as_mut() {
                            sheet.saving = Saving::Assigning;
                        }
                        vec![send(assign)]
                    }
                    _ => Vec::new(),
                }
            }
            Event::Assigned(binding) => {
                self.avatars.record_binding(binding);
                // The screen closes when its save went through; one that was closed meanwhile has
                // nothing to close.
                self.avatar_sheet = None;
                Vec::new()
            }
            Event::Failed { step, refusal } => {
                if !self.avatar_face_failed(step, &refusal) {
                    self.avatar_failed(step, &refusal);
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

    fn avatar_failed(&mut self, step: Step, refusal: &Refusal) {
        let stale = refusal.kind == Some(ErrorKind::StaleVersion);
        let binding = self
            .avatar_sheet
            .as_ref()
            .and_then(|sheet| self.avatars.binding_for(&sheet.workspace_id))
            .cloned();
        let Some(sheet) = self.avatar_sheet.as_mut() else {
            return;
        };
        sheet.saving = Saving::No;
        if step == Step::Create {
            sheet.intake.working = false;
            sheet.intake.failure = Some(refusal.message.clone());
            return;
        }
        if stale && step == Step::Assign {
            // The workspace's avatar was changed elsewhere: the screen shows the new settings.
            if let Some(binding) = &binding {
                let draft = crate::avatar_settings::Draft::of_binding(binding);
                sheet.saved = draft.clone();
                sheet.draft = draft;
            }
            sheet.failure = Some(
                "This workspace's avatar was changed elsewhere. The screen shows the new settings: make your change again."
                    .to_owned(),
            );
        } else {
            sheet.failure = Some(refusal.message.clone());
        }
    }
}
