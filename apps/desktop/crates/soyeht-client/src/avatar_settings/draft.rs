//! What the person has chosen on the avatar screen for one workspace, as plain strings: the empty
//! string is "not chosen", which the wire leaves out.

use super::commands::Assignment;
use soyeht_protocol::{AvatarBinding, AvatarHearing, AvatarVoice};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Draft {
    pub avatar_id: String,
    /// The name typed over the avatar's own, none while the person left it alone.
    pub edited_name: Option<String>,
    pub harness: String,
    pub model: String,
    pub effort: String,
    pub hearing_provider: String,
    /// A language of the hearing provider's list; empty lets the provider detect it.
    pub hearing_language: String,
    pub voice_provider: String,
    pub voice_id: String,
    pub persona: String,
}

impl Draft {
    /// The draft that says what `binding` says.
    pub fn of_binding(binding: &AvatarBinding) -> Self {
        Self {
            avatar_id: binding.avatar_id.clone(),
            edited_name: None,
            harness: binding.harness.clone(),
            model: binding.model.clone().unwrap_or_default(),
            effort: binding.effort.clone().unwrap_or_default(),
            hearing_provider: binding
                .hearing
                .as_ref()
                .map_or_else(String::new, |hearing| hearing.provider_id.clone()),
            hearing_language: binding
                .hearing
                .as_ref()
                .and_then(|hearing| hearing.language.clone())
                .unwrap_or_default(),
            voice_provider: binding
                .voice
                .as_ref()
                .map_or_else(String::new, |voice| voice.provider_id.clone()),
            voice_id: binding
                .voice
                .as_ref()
                .map_or_else(String::new, |voice| voice.voice_id.clone()),
            persona: binding.persona.clone(),
        }
    }

    /// Choosing another agent drops the model and effort of the previous one.
    pub fn choose_harness(&mut self, id: &str) {
        if self.harness != id {
            id.clone_into(&mut self.harness);
            self.model.clear();
            self.effort.clear();
        }
    }

    /// Keeps every field changed from `base`, and takes `remote` for every field left alone.
    /// Coupled fields stay together when their provider changed.
    pub fn merged(&self, base: &Self, remote: &Self) -> Self {
        let mut result = remote.clone();
        if self.avatar_id != base.avatar_id {
            result.avatar_id.clone_from(&self.avatar_id);
            result.edited_name.clone_from(&self.edited_name);
        } else if self.edited_name != base.edited_name && remote.avatar_id == base.avatar_id {
            result.edited_name.clone_from(&self.edited_name);
        }
        if self.harness != base.harness {
            result.harness.clone_from(&self.harness);
            result.model.clone_from(&self.model);
            result.effort.clone_from(&self.effort);
        } else if remote.harness == base.harness {
            if self.model != base.model {
                result.model.clone_from(&self.model);
            }
            if self.effort != base.effort {
                result.effort.clone_from(&self.effort);
            }
        }
        if self.hearing_provider != base.hearing_provider {
            result.hearing_provider.clone_from(&self.hearing_provider);
            result.hearing_language.clone_from(&self.hearing_language);
        } else if self.hearing_language != base.hearing_language
            && remote.hearing_provider == base.hearing_provider
        {
            result.hearing_language.clone_from(&self.hearing_language);
        }
        if self.voice_provider != base.voice_provider {
            result.voice_provider.clone_from(&self.voice_provider);
            result.voice_id.clone_from(&self.voice_id);
        } else if self.voice_id != base.voice_id && remote.voice_provider == base.voice_provider {
            result.voice_id.clone_from(&self.voice_id);
        }
        if self.persona != base.persona {
            result.persona.clone_from(&self.persona);
        }
        result
    }

    /// The call `avatar.assign` takes for `workspace_id`.
    pub fn assignment(&self, workspace_id: &str, base_revision: &str) -> Assignment {
        let set = |text: &str| (!text.is_empty()).then(|| text.to_owned());
        Assignment {
            workspace_id: workspace_id.to_owned(),
            avatar_id: self.avatar_id.clone(),
            harness: self.harness.clone(),
            model: set(&self.model),
            effort: set(&self.effort),
            hearing: set(&self.hearing_provider).map(|provider_id| AvatarHearing {
                provider_id,
                language: set(&self.hearing_language),
            }),
            voice: (!self.voice_provider.is_empty() && !self.voice_id.is_empty()).then(|| {
                AvatarVoice {
                    provider_id: self.voice_provider.clone(),
                    voice_id: self.voice_id.clone(),
                }
            }),
            persona: self.persona.clone(),
            base_revision: base_revision.to_owned(),
        }
    }
}
