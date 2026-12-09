//! The avatar part of the replica (contract 19): which pane is a workspace's avatar, what its voice
//! session is made from, and what the avatar's conversation asks of the agent view it follows. The
//! library and the bindings are `crate::avatars`.

use super::{Effect, State};
use crate::{avatars::AvatarVoiceChoice, commands::Command};
use serde_json::Value;
use soyeht_protocol::{AvatarBinding, AvatarChangedEvent, AvatarListResult, Pane};

impl State {
    /// The engine's answer to `avatar.list`.
    pub(super) fn adopt_avatar_list(&mut self, list: AvatarListResult) -> Vec<Effect> {
        self.avatars.adopt(list);
        Vec::new()
    }

    /// The engine changed an avatar, or the avatar a workspace has.
    pub(super) fn avatar_changed(&mut self, params: Value) -> serde_json::Result<Vec<Effect>> {
        self.avatars
            .changed(serde_json::from_value::<AvatarChangedEvent>(params)?);
        Ok(Vec::new())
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
