//! The avatar screen of one workspace: its draft, the picture on its way into the library, and
//! where a save is. The window draws it and changes nothing itself; the rules are here, where
//! `cargo test` covers them.

use super::{
    Blocker, Choices, Draft, PERSONA_SUGGESTION, VOICE_TEST_NOT_READY,
    commands::Assignment,
    picture::{AvatarPicture, PictureFailure},
    sample_line,
};
use crate::harness_picker;
use soyeht_protocol::{Avatar, AvatarBinding, HarnessInfo, limits};

/// What the screen reads from the replica to decide, besides its own draft.
#[derive(Clone, Copy)]
pub struct Facts<'a> {
    pub avatars: &'a [Avatar],
    pub harnesses: &'a [HarnessInfo],
    pub choices: &'a Choices,
    pub connected: bool,
}

/// The sentence of the voice test and the voice that says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceTest {
    pub provider: String,
    pub voice: Option<String>,
    /// The hearing language chosen, which a voice that speaks one language only is held to.
    pub language: Option<String>,
    pub line: String,
}

/// A picture on its way into the library: chosen from a file, shown, named, and then added.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Intake {
    /// The picture chosen and not yet added.
    pub picture: Option<AvatarPicture>,
    /// The chosen picture drawn small.
    pub face: Option<Vec<u8>>,
    /// What the person calls the avatar; the file's name until they type their own.
    pub name: String,
    /// What went wrong the last time, in words for the person.
    pub failure: Option<String>,
    /// A picture is being read or added.
    pub working: bool,
    /// The name this picture was last sent under, and the key of that request.
    pub(crate) attempt: Option<(String, String)>,
}

/// Where a save is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Saving {
    #[default]
    No,
    Renaming,
    Assigning,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Sheet {
    pub workspace_id: String,
    pub draft: Draft,
    pub(crate) saved: Draft,
    pub(crate) saved_revision: String,
    pub intake: Intake,
    /// Why the last save or addition did not happen.
    pub failure: Option<String>,
    pub(crate) saving: Saving,
    /// The face section: the provider chosen and what is under "Advanced".
    pub face: super::FaceDraft,
    /// The workspace had an avatar when the screen opened: it changes it instead of giving one.
    pub has_binding: bool,
    /// Waiting for `avatar.list` after a `stale_version` refusal to merge the engine's latest.
    pub(crate) stale_reload: bool,
}

impl Sheet {
    /// The screen of `workspace_id`, starting from its binding or, for a workspace with no avatar,
    /// from the choices such a workspace starts with.
    pub fn open(
        workspace_id: &str,
        binding: Option<&AvatarBinding>,
        harnesses: &[HarnessInfo],
        preferred: Option<&str>,
        choices: &Choices,
    ) -> Self {
        let draft = binding.map_or_else(
            || starting_draft(harnesses, preferred, choices),
            Draft::of_binding,
        );
        Self {
            workspace_id: workspace_id.to_owned(),
            saved: draft.clone(),
            saved_revision: binding.map_or_else(|| "0".to_owned(), |b| b.revision.clone()),
            draft,
            intake: Intake::default(),
            failure: None,
            saving: Saving::No,
            face: super::FaceDraft::default(),
            has_binding: binding.is_some(),
            stale_reload: false,
        }
    }

    /// Takes `binding` for fields the person did not touch and keeps their edits.
    pub(crate) fn merge_remote(&mut self, binding: &AvatarBinding) {
        let remote = Draft::of_binding(binding);
        self.draft = self.draft.merged(&self.saved, &remote);
        self.saved = remote;
        self.saved_revision.clone_from(&binding.revision);
        self.has_binding = true;
        if !self.has_changes() {
            self.failure = None;
        }
    }

    /// What a workspace with no avatar starts from, for what was not there when the screen opened:
    /// the agents arrive after the screen, and so do the hearings and voices of this device (the
    /// voice catalogue is read off the window's thread). Something already chosen is left alone, and
    /// what is filled in is not a change to save.
    pub fn settle_defaults(
        &mut self,
        harnesses: &[HarnessInfo],
        preferred: Option<&str>,
        choices: &Choices,
    ) {
        if self.has_binding {
            return;
        }
        let start = starting_draft(harnesses, preferred, choices);
        let fill = |draft: &mut Draft| {
            let missing = |chosen: &str, offered: &str| chosen.is_empty() && !offered.is_empty();
            if missing(&draft.harness, &start.harness) {
                draft.harness.clone_from(&start.harness);
            }
            if missing(&draft.hearing_provider, &start.hearing_provider) {
                draft.hearing_provider.clone_from(&start.hearing_provider);
            }
            if missing(&draft.voice_provider, &start.voice_provider) {
                draft.voice_provider.clone_from(&start.voice_provider);
                draft.voice_id.clone_from(&start.voice_id);
            }
        };
        fill(&mut self.draft);
        fill(&mut self.saved);
    }

    pub fn is_saving(&self) -> bool {
        self.saving != Saving::No
    }

    /// The avatar's name as typed, else as the library has it.
    pub fn name(&self, facts: &Facts) -> String {
        self.draft
            .edited_name
            .clone()
            .or_else(|| self.selected(facts).map(|avatar| avatar.name.clone()))
            .unwrap_or_default()
    }

    pub fn set_name(&mut self, typed: &str, facts: &Facts) {
        if self.is_saving() {
            return;
        }
        let own = self.selected(facts).map(|avatar| avatar.name.as_str());
        self.draft.edited_name = (Some(typed) != own).then(|| typed.to_owned());
    }

    pub fn selected<'a>(&self, facts: &Facts<'a>) -> Option<&'a Avatar> {
        facts
            .avatars
            .iter()
            .find(|avatar| avatar.avatar_id == self.draft.avatar_id)
    }

    /// Chooses `avatar`. An avatar that has a voice of its own brings it to a workspace that has no
    /// avatar yet, when this device can use that voice.
    pub fn select(&mut self, avatar: &Avatar, choices: &Choices) {
        if self.is_saving() || avatar.avatar_id == self.draft.avatar_id {
            return;
        }
        self.draft.avatar_id.clone_from(&avatar.avatar_id);
        self.draft.edited_name = None;
        if !self.has_binding
            && let Some(voice) = &avatar.voice
            && choices
                .voice_option(&voice.provider_id)
                .is_some_and(|option| option.row.is_usable())
        {
            self.draft.voice_provider.clone_from(&voice.provider_id);
            self.draft.voice_id.clone_from(&voice.voice_id);
        }
    }

    pub fn persona_is_suggestion(&self) -> bool {
        self.draft.persona == PERSONA_SUGGESTION
    }

    pub fn use_suggested_persona(&mut self) {
        if !self.is_saving() {
            PERSONA_SUGGESTION.clone_into(&mut self.draft.persona);
        }
    }

    /// Chooses the hearing provider when this device can use it; the language goes back to the
    /// provider's own detection.
    pub fn choose_hearing(&mut self, id: &str, choices: &Choices) {
        if self.is_saving() {
            return;
        }
        let usable = choices
            .hearing_option(id)
            .is_some_and(|option| option.row.is_usable());
        if usable && id != self.draft.hearing_provider {
            id.clone_into(&mut self.draft.hearing_provider);
            self.draft.hearing_language.clear();
        }
    }

    /// Chooses the voice provider when this device can use it, and its first voice.
    pub fn choose_voice_provider(&mut self, id: &str, choices: &Choices) {
        if self.is_saving() {
            return;
        }
        let Some(option) = choices
            .voice_option(id)
            .filter(|option| option.row.is_usable())
        else {
            return;
        };
        if id != self.draft.voice_provider {
            id.clone_into(&mut self.draft.voice_provider);
            self.draft.voice_id = option
                .voices
                .first()
                .map(|voice| voice.id.clone())
                .unwrap_or_default();
        }
    }

    /// What the "Test voice" button speaks, and with which voice, or why it cannot.
    pub fn voice_test(&self, facts: &Facts) -> Result<VoiceTest, &'static str> {
        let draft = &self.draft;
        let ready = facts
            .choices
            .voice_option(&draft.voice_provider)
            .is_some_and(|option| option.row.is_usable());
        if !ready {
            return Err(VOICE_TEST_NOT_READY);
        }
        let set = |text: &str| (!text.is_empty()).then(|| text.to_owned());
        Ok(VoiceTest {
            provider: draft.voice_provider.clone(),
            voice: set(&draft.voice_id),
            language: set(&draft.hearing_language),
            line: sample_line(self.name(facts).trim()),
        })
    }

    /// What stops the workspace from getting this avatar, or none when it can.
    pub fn blocker(&self, facts: &Facts) -> Option<Blocker> {
        if self.selected(facts).is_none() {
            return Some(Blocker::NoAvatar);
        }
        let name = self.name(facts);
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Some(Blocker::NameBlank);
        }
        if trimmed.chars().count() > limits::AVATAR_NAME_CHARS {
            return Some(Blocker::NameTooLong);
        }
        if self.draft.harness.is_empty() {
            return Some(Blocker::NoAgent);
        }
        if !facts
            .harnesses
            .iter()
            .any(|harness| harness.id == self.draft.harness && harness.available)
        {
            return Some(Blocker::AgentNotReady);
        }
        if self.draft.persona.chars().count() > limits::AVATAR_PERSONA_CHARS {
            return Some(Blocker::PersonaTooLong);
        }
        // A provider this device does not know is another device's: it is not this device's to
        // block on, and saving keeps it as it is.
        if facts
            .choices
            .hearing_option(&self.draft.hearing_provider)
            .is_some_and(|option| !option.row.is_usable())
        {
            return Some(Blocker::HearingNotReady);
        }
        if facts
            .choices
            .voice_option(&self.draft.voice_provider)
            .is_some_and(|option| !option.row.is_usable() || self.draft.voice_id.is_empty())
        {
            return Some(Blocker::VoiceNotReady);
        }
        None
    }

    /// There is something to save: the draft differs from what the workspace has.
    pub fn has_changes(&self) -> bool {
        self.draft != self.saved
    }

    pub fn can_save(&self, facts: &Facts) -> bool {
        self.selected(facts).is_some()
            && self.blocker(facts).is_none()
            && self.has_changes()
            && !self.is_saving()
            && facts.connected
    }

    /// What the bar under the screen says: a failure, that the connection is down, or what stops
    /// Save.
    pub fn status_text(&self, facts: &Facts) -> Option<String> {
        self.failure.clone().or_else(|| {
            if facts.connected {
                self.blocker(facts).map(Blocker::explanation)
            } else {
                Some("Reconnecting to the engine\u{2026}".to_owned())
            }
        })
    }

    /// The call that gives the workspace the avatar, with the revision of the binding held.
    pub(crate) fn assignment(&self, base_revision: &str) -> Assignment {
        self.draft.assignment(&self.workspace_id, base_revision)
    }

    /// A picture was read: it is shown, and named after its file until the person types a name.
    pub fn picture_chosen(
        &mut self,
        result: Result<AvatarPicture, PictureFailure>,
        file_name: &str,
    ) {
        self.intake.working = false;
        match result {
            Ok(picture) => {
                self.intake.face = picture.face();
                self.intake.picture = Some(picture);
                self.intake.attempt = None;
                self.intake.failure = None;
                if self.intake.name.trim().is_empty() {
                    self.intake.name = file_name
                        .trim()
                        .chars()
                        .take(limits::AVATAR_NAME_CHARS)
                        .collect();
                }
            }
            Err(failure) => self.intake.failure = Some(failure.message().to_owned()),
        }
    }

    /// Why the chosen picture cannot be added, or none when it can.
    pub fn intake_blocker(&self, library: usize) -> Option<String> {
        let name = self.intake.name.trim();
        if self.intake.picture.is_none() {
            Some("Choose a picture of a face.".to_owned())
        } else if name.is_empty() {
            Some("Give the avatar a name.".to_owned())
        } else if name.chars().count() > limits::AVATAR_NAME_CHARS {
            Some(format!(
                "A name takes at most {} characters.",
                limits::AVATAR_NAME_CHARS
            ))
        } else if library >= limits::AVATAR_COUNT {
            Some(format!(
                "The library holds {} avatars, which is the most.",
                limits::AVATAR_COUNT
            ))
        } else {
            None
        }
    }
}

/// The choices a workspace with no avatar starts from: the preferred agent, the first hearing and
/// the first voice this device can use, and the persona the screen suggests.
fn starting_draft(harnesses: &[HarnessInfo], preferred: Option<&str>, choices: &Choices) -> Draft {
    let mut start = Draft {
        harness: harness_picker::default_harness(harnesses, None, preferred)
            .map(|harness| harness.id.clone())
            .unwrap_or_default(),
        persona: PERSONA_SUGGESTION.to_owned(),
        ..Draft::default()
    };
    if let Some(hearing) = choices.hearing.iter().find(|option| option.row.is_usable()) {
        start.hearing_provider.clone_from(&hearing.row.id);
    }
    if let Some(voice) = choices.voices.iter().find(|option| option.row.is_usable()) {
        start.voice_provider.clone_from(&voice.row.id);
        start.voice_id = voice
            .voices
            .first()
            .map(|choice| choice.id.clone())
            .unwrap_or_default();
    }
    start
}
