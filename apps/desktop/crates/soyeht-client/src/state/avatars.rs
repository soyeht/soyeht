//! The avatar part of the replica (contract 19): which pane is a workspace's avatar, what its voice
//! session is made from, and what the avatar's conversation asks of the agent view it follows. The
//! library and the bindings are `crate::avatars`.

use super::{Effect, State};
use crate::avatar_build::BuildStep;
use crate::{
    avatars::AvatarVoiceChoice,
    commands::Command,
    event::{PackageOutcome, PackageReport},
};
use serde_json::Value;
use soyeht_protocol::{
    AvatarBinding, AvatarBuildProgressEvent, AvatarChangedEvent, AvatarListResult, Pane,
};

impl State {
    /// The engine's answer to `avatar.list`.
    pub(super) fn adopt_avatar_list(&mut self, list: AvatarListResult) -> Vec<Effect> {
        self.avatars.adopt(list);
        if let Some(workspace_id) = self
            .avatar_sheet
            .as_ref()
            .filter(|sheet| sheet.stale_reload)
            .map(|sheet| sheet.workspace_id.clone())
        {
            let binding = self.avatars.binding_for(&workspace_id).cloned();
            if let Some(sheet) = self.avatar_sheet.as_mut() {
                sheet.stale_reload = false;
                if let Some(binding) = &binding {
                    sheet.merge_remote(binding);
                }
            }
        }
        // The whole library has been read: the packages of avatars that are gone are forgotten.
        let mut effects = vec![Effect::KeepAvatarPackages(self.avatars.library_ids())];
        effects.extend(self.lost_packages(|_| true));
        effects.extend(self.avatar_package_effects());
        effects
    }

    /// Forgets the packages the engine holds no more, of the avatars `which` takes.
    fn lost_packages(&self, which: impl Fn(&str) -> bool) -> Vec<Effect> {
        self.avatars
            .without_a_package()
            .filter(|avatar| which(&avatar.avatar_id))
            .map(|avatar| Effect::ForgetAvatarPackage(avatar.avatar_id.clone()))
            .collect()
    }

    /// The packages this window has to have and has not asked for.
    fn avatar_package_effects(&mut self) -> Vec<Effect> {
        self.avatars
            .wanted_packages()
            .into_iter()
            .map(|avatar| Effect::FetchAvatarPackage(Box::new(avatar)))
            .collect()
    }

    /// The engine changed an avatar, or the avatar a workspace has.
    pub(super) fn avatar_changed(&mut self, params: Value) -> serde_json::Result<Vec<Effect>> {
        let event = serde_json::from_value::<AvatarChangedEvent>(params)?;
        let (id, removed) = (event.avatar_id.clone(), event.removed == Some(true));
        if removed || event.avatar.is_some() {
            self.avatar_face.heard_of(&id);
        }
        self.avatars.changed(event);
        let mut effects = self.lost_packages(|avatar_id| avatar_id == id);
        if removed {
            effects.push(Effect::ForgetAvatarPackage(id));
        }
        effects.extend(self.avatar_package_effects());
        Ok(effects)
    }

    /// The engine says how far it is in making an avatar's face (`avatar.build.progress`, not durable).
    pub(super) fn avatar_build_progress(
        &mut self,
        params: Value,
    ) -> serde_json::Result<Vec<Effect>> {
        let event = serde_json::from_value::<AvatarBuildProgressEvent>(params)?;
        let step = BuildStep {
            stage: event.stage,
            done: event.done,
            total: event.total,
        };
        self.avatars.progress(&event.avatar_id, step);
        Ok(Vec::new())
    }

    /// The avatar a workspace has, as its tab shows it: its id and its name. A binding whose
    /// avatar is not in the library yet has none to show.
    pub fn workspace_avatar(&self, workspace_id: &str) -> Option<(&str, &str)> {
        let binding = self.avatars.binding_for(workspace_id)?;
        let avatar = self.avatars.avatar(&binding.avatar_id)?;
        Some((avatar.avatar_id.as_str(), avatar.name.as_str()))
    }

    /// What a pane says in place of the face of `avatar_id`, which this device does not have.
    pub fn avatar_face_caption(&self, avatar_id: &str) -> String {
        self.avatars.face_caption(avatar_id)
    }

    /// A package was brought, or was not: a failed one is asked for again at the next change.
    pub(super) fn package_arrived(&mut self, report: &PackageReport) -> Vec<Effect> {
        if report.outcome == PackageOutcome::Failed {
            self.avatars.package_failed(&report.avatar_id);
        }
        Vec::new()
    }

    /// Something besides a screen starts or stops following the conversation of `pane_id` (an
    /// avatar that reads its replies aloud). It is kept as if shown while it does. When it begins,
    /// the view is not current until the newest page lands, and the one command that reads that
    /// page is returned: what the pane said before is history, and a view that has not read it yet
    /// must not be taken for one that has.
    pub fn follow_agent(&mut self, pane_id: &str, followed: bool) -> Option<Command> {
        let began = self.agents.get_mut(pane_id)?.set_followed(followed);
        self.settle_agent_windows();
        let view = self.agents.get_mut(pane_id)?;
        if began {
            view.read_asked();
        }
        let epoch = view.read_epoch();
        began.then(|| Command::LoadTranscript {
            pane_id: pane_id.to_owned(),
            epoch,
        })
    }

    /// What a voice session of the avatar behind `pane` is made from.
    pub fn avatar_voice_of(&self, pane: &Pane) -> Option<AvatarVoiceChoice> {
        self.avatars.voice_choice(pane)
    }

    /// The binding of the avatar behind `pane`, when it is its workspace's avatar pane.
    pub fn avatar_binding_of(&self, pane: &Pane) -> Option<&AvatarBinding> {
        self.avatars.binding_of(pane)
    }
}
