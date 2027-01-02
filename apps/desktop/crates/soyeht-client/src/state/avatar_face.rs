//! The face section of the avatar screen's part of the replica (contract 19 sections 9 to 11): what
//! the engine says making a face needs, what the person chose, and the requests that follow.

use super::{Effect, State};
use crate::{
    avatar_build::BuildStep,
    avatar_settings::{
        Command as AvatarCommand, Event, FaceAction, FaceFacts, FaceState, ModelFacts,
        ProviderFacts, Step, disclosure, key_host,
    },
    commands::Command,
    pairing::Refusal,
};
use serde_json::Value;
use soyeht_platform::secret::Secret;
use soyeht_protocol::{AvatarImageProvider, AvatarModelsProgressEvent, AvatarModelsStatus};
use std::collections::HashSet;

fn send(command: AvatarCommand) -> Effect {
    Effect::Send(Command::Avatar(command))
}

/// What the engine says: the catalogue of image providers (with whether it holds a key for each)
/// and the face models, and the last step of an install that runs.
#[derive(Debug, Clone, Default)]
pub(crate) struct FaceReplica {
    providers: Vec<AvatarImageProvider>,
    models: Option<AvatarModelsStatus>,
    step: Option<BuildStep>,
    /// The engine said nothing newer of the providers, or of the models, since they were asked
    /// for: the answer may take their place.
    asked: Asked,
    /// The install was asked for, and the engine told nothing of the models since.
    installing: bool,
    /// The avatars whose face was asked for, and of which the engine told nothing since.
    making: HashSet<String>,
}

#[derive(Debug, Clone, Copy, Default)]
struct Asked {
    providers: bool,
    models: bool,
}

impl FaceReplica {
    fn record(&mut self, provider: AvatarImageProvider) {
        self.asked.providers = false;
        match self
            .providers
            .iter_mut()
            .find(|known| known.id == provider.id)
        {
            Some(known) => *known = provider,
            None => self.providers.push(provider),
        }
    }

    /// What the engine told of `avatar_id` is newer than the answer that its face is being made.
    pub(super) fn heard_of(&mut self, avatar_id: &str) {
        self.making.remove(avatar_id);
    }

    fn adopt(&mut self, status: AvatarModelsStatus) {
        if !status.installing {
            self.step = None;
        }
        self.models = Some(status);
    }

    pub(super) fn disconnected(&mut self) {
        if let Some(models) = self.models.as_mut() {
            models.installing = false;
        }
        self.step = None;
        self.asked = Asked::default();
        self.installing = false;
        self.making.clear();
    }
}

impl State {
    /// The catalogue, in the order the screen lists it.
    pub fn avatar_face_providers(&self) -> &[AvatarImageProvider] {
        &self.avatar_face.providers
    }

    /// The provider the person picked, or the first of the catalogue.
    pub fn avatar_face_provider(&self) -> Option<&AvatarImageProvider> {
        let sheet = self.avatar_sheet.as_ref()?;
        let providers = &self.avatar_face.providers;
        sheet
            .face
            .provider
            .as_deref()
            .and_then(|id| providers.iter().find(|provider| provider.id == id))
            .or_else(|| providers.first())
    }

    /// The address a call will use: what the person typed, else the entry's own.
    fn face_address(&self) -> Option<String> {
        let typed = self.avatar_sheet.as_ref()?.face.endpoint.trim();
        let provider = self.avatar_face_provider()?;
        if typed.is_empty() {
            provider.endpoint.clone()
        } else {
            Some(typed.to_owned())
        }
    }

    /// The address to send, or `None` when the entry's own is meant.
    fn face_endpoint(&self) -> Option<String> {
        let typed = &self.avatar_sheet.as_ref()?.face.endpoint;
        Self::unless_own(typed, self.avatar_face_provider()?.endpoint.as_ref())
    }

    fn face_model(&self) -> Option<String> {
        let typed = &self.avatar_sheet.as_ref()?.face.model;
        Self::unless_own(typed, self.avatar_face_provider()?.model.as_ref())
    }

    /// What the person typed, when it is something and not what the entry already says.
    fn unless_own(typed: &str, own: Option<&String>) -> Option<String> {
        let typed = typed.trim();
        (!typed.is_empty() && Some(typed) != own.map(String::as_str)).then(|| typed.to_owned())
    }

    /// The engine holds a key for the provider at the address in use.
    pub fn avatar_face_has_key(&self) -> bool {
        let (Some(provider), Some(address)) = (self.avatar_face_provider(), self.face_address())
        else {
            return false;
        };
        key_host(&address).is_some_and(|host| provider.key_hosts.contains(&host))
    }

    /// What the provider receives and its terms, which the screen names before the first use.
    pub fn avatar_face_disclosure(&self) -> Option<String> {
        let provider = self.avatar_face_provider()?;
        Some(disclosure(
            &provider.sends,
            &provider.license.name,
            provider.license.commercial_use,
        ))
    }

    /// Whether the key field must be emptied as the screen is drawn: it was typed for another
    /// provider than the one in use now.
    pub fn avatar_face_key_field_stale(&mut self) -> bool {
        let owner = self
            .avatar_face_provider()
            .map(|provider| provider.id.clone());
        match self.avatar_sheet.as_mut() {
            Some(sheet) => sheet.face.key_field_changed_owner(owner.as_deref()),
            None => false,
        }
    }

    /// What the section says and offers.
    pub fn avatar_face_state(&self) -> Option<FaceState> {
        let sheet = self.avatar_sheet.as_ref()?;
        let avatar = self.avatars.avatar(&sheet.draft.avatar_id);
        let missing: Vec<_> = self
            .avatar_face
            .models
            .iter()
            .flat_map(|status| &status.models)
            .filter(|model| !model.installed)
            .collect();
        let models = match &self.avatar_face.models {
            Some(status) => {
                // An empty list with a failure means the builder could not report what is installed.
                let unread = status.models.is_empty() && status.failure.is_some();
                ModelFacts {
                    known: true,
                    installed: !unread && missing.is_empty(),
                    installing: status.installing,
                    failure: status
                        .failure
                        .clone()
                        .or_else(|| missing.iter().find_map(|model| model.reason.clone())),
                    step: self.avatar_face.step.clone(),
                    bytes: missing
                        .iter()
                        .filter_map(|model| model.bytes.as_deref()?.parse::<u64>().ok())
                        .sum(),
                }
            }
            None => ModelFacts::default(),
        };
        let facts = FaceFacts {
            avatar: avatar.is_some(),
            build: avatar.and_then(|avatar| avatar.build.clone()),
            step: avatar.and_then(|avatar| self.avatars.step_of(&avatar.avatar_id).cloned()),
            models,
            provider: self.avatar_face_provider().map(|provider| ProviderFacts {
                needs_key: provider.needs_key,
                key_for_address: self.avatar_face_has_key(),
            }),
            busy: sheet.face.busy,
        };
        Some(FaceState::of(&facts))
    }

    fn begin(&mut self) -> bool {
        match self.avatar_sheet.as_mut() {
            Some(sheet) if !sheet.face.busy => {
                sheet.face.busy = true;
                sheet.face.failure = None;
                true
            }
            _ => false,
        }
    }

    pub(super) fn load_face(&mut self) -> Effect {
        self.avatar_face.asked = Asked {
            providers: true,
            models: true,
        };
        send(AvatarCommand::LoadFace)
    }

    /// The person pressed the button the section offers.
    pub fn avatar_face_perform(&mut self) -> Vec<Effect> {
        let Some(state) = self.avatar_face_state().filter(|state| state.enabled) else {
            return Vec::new();
        };
        let command = match state.action {
            FaceAction::None => return Vec::new(),
            FaceAction::InstallModels => AvatarCommand::InstallModels,
            FaceAction::MakeFace | FaceAction::TryAgain => {
                let (Some(provider), Some(sheet)) =
                    (self.avatar_face_provider(), self.avatar_sheet.as_ref())
                else {
                    return Vec::new();
                };
                AvatarCommand::MakeFace {
                    avatar_id: sheet.draft.avatar_id.clone(),
                    provider_id: provider.id.clone(),
                    endpoint: self.face_endpoint(),
                    model: self.face_model(),
                }
            }
        };
        if !self.begin() {
            return Vec::new();
        }
        match &command {
            AvatarCommand::MakeFace { avatar_id, .. } => {
                self.avatar_face.making.insert(avatar_id.clone());
            }
            _ => self.avatar_face.installing = true,
        }
        vec![send(command)]
    }

    /// The person chose "Save the key": it goes in this one request, and the caller forgets it.
    pub fn avatar_face_save_key(&mut self, key: String) -> Vec<Effect> {
        let key = key.trim().to_owned();
        let Some(provider) = self.avatar_face_provider().filter(|p| p.needs_key) else {
            return Vec::new();
        };
        if key.is_empty() {
            return Vec::new();
        }
        let command = AvatarCommand::SetKey {
            provider_id: provider.id.clone(),
            endpoint: self.face_endpoint(),
            key: Secret::new(key),
        };
        if !self.begin() {
            return Vec::new();
        }
        vec![send(command)]
    }

    pub fn avatar_face_clear_key(&mut self) -> Vec<Effect> {
        let Some(provider) = self.avatar_face_provider() else {
            return Vec::new();
        };
        // Send the address in use even when it is the provider's default: omitting it clears all keys.
        let command = AvatarCommand::ClearKey {
            provider_id: provider.id.clone(),
            endpoint: self.face_address(),
        };
        if !self.begin() {
            return Vec::new();
        }
        vec![send(command)]
    }

    pub(super) fn avatar_models_changed(
        &mut self,
        params: Value,
    ) -> serde_json::Result<Vec<Effect>> {
        self.avatar_face.adopt(serde_json::from_value(params)?);
        self.avatar_face.installing = false;
        self.avatar_face.asked.models = false;
        Ok(Vec::new())
    }

    /// `avatar.models.progress`: a step of an install that runs.
    pub(super) fn avatar_models_progress(
        &mut self,
        params: Value,
    ) -> serde_json::Result<Vec<Effect>> {
        let event = serde_json::from_value::<AvatarModelsProgressEvent>(params)?;
        if self
            .avatar_face
            .models
            .as_ref()
            .is_some_and(|status| status.installing)
        {
            self.avatar_face.step = Some(BuildStep {
                stage: event.stage,
                done: event.done,
                total: event.total,
            });
        }
        Ok(Vec::new())
    }

    /// What the engine answered a call of the face section. An event that is not one comes back.
    pub(super) fn avatar_face_event(&mut self, event: Event) -> Option<Event> {
        let idle = |state: &mut Self| {
            if let Some(sheet) = state.avatar_sheet.as_mut() {
                sheet.face.busy = false;
            }
        };
        match event {
            Event::FaceRead { providers, models } => {
                if self.avatar_face.asked.providers {
                    self.avatar_face.providers = providers;
                }
                if self.avatar_face.asked.models {
                    self.avatar_face.adopt(models);
                }
                // The provider the person picked may have left the catalogue: what was typed for
                // it is not for the one that takes its place.
                let picked = self
                    .avatar_sheet
                    .as_ref()
                    .and_then(|sheet| sheet.face.provider.clone());
                let gone = picked.is_some_and(|id| {
                    !self
                        .avatar_face
                        .providers
                        .iter()
                        .any(|known| known.id == id)
                });
                if let (true, Some(sheet)) = (gone, self.avatar_sheet.as_mut()) {
                    sheet.face.forget_provider();
                }
            }
            Event::ModelsInstalling(status) => {
                if std::mem::take(&mut self.avatar_face.installing) {
                    self.avatar_face.adopt(status);
                    self.avatar_face.asked.models = false;
                }
                idle(self);
            }
            Event::KeyChanged(provider) => {
                self.avatar_face.record(provider);
                idle(self);
            }
            Event::FaceStarted(avatar) => {
                if self.avatar_face.making.remove(&avatar.avatar_id) {
                    self.avatars.record_avatar(avatar);
                }
                idle(self);
            }
            other => return Some(other),
        }
        None
    }

    /// A call of the face section failed: its words are shown under the section, except for the
    /// read, which an engine that does not know the calls fails and the screen does without.
    pub(super) fn avatar_face_failed(&mut self, step: Step, refusal: &Refusal) -> bool {
        if !matches!(step, Step::Face | Step::Models | Step::Key | Step::Make) {
            return false;
        }
        if let Some(sheet) = self.avatar_sheet.as_mut().filter(|_| step != Step::Face) {
            sheet.face.busy = false;
            sheet.face.failure = Some(refusal.message.clone());
        }
        true
    }
}
