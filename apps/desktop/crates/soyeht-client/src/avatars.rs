//! What the engine says of the avatars (contract 19): the library, and the avatar each open
//! workspace has. The engine keeps the answer (`avatar.list` when a connection begins,
//! `avatar.changed` after); this replica only holds it. A workspace's avatar pane is its chief
//! agent pane, when the workspace has an avatar.

use crate::avatar_build::{BuildStep, face_caption};
use soyeht_protocol::{
    AgentPaneRole, Avatar, AvatarBinding, AvatarChangedEvent, AvatarListResult, EngineCapability,
    Pane, PaneMode,
};
use std::collections::{HashMap, HashSet};

/// What a voice session is made from, as the binding and the avatar say it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AvatarVoiceChoice {
    pub hearing_provider: Option<String>,
    pub language: Option<String>,
    pub voice_provider: Option<String>,
    pub voice: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Avatars {
    /// Every avatar of the library, oldest first.
    avatars: Vec<Avatar>,
    /// The binding of each open workspace that has an avatar, by workspace.
    bindings: HashMap<String, AvatarBinding>,
    /// The engine of this connection offers `avatars` (its snapshot says so).
    offered: bool,
    /// The package hash that was asked for, by avatar, on this connection: a package is asked for
    /// once, and again when the engine builds another or the request failed.
    requested: HashMap<String, String>,
    /// The last step the engine reported for each avatar being built: it is forgotten when the avatar
    /// is not being built any more.
    steps: HashMap<String, BuildStep>,
    /// What changed since the list was last asked for, by avatar and by workspace: the list may
    /// have been read before it.
    newer_avatars: HashSet<String>,
    newer_bindings: HashSet<String>,
}

impl Avatars {
    /// What a new connection's snapshot says the engine offers: only an engine that offers
    /// `avatars` is asked for them, and one that does not has none to show.
    pub fn note_capabilities(&mut self, capabilities: &[serde_json::Value]) {
        self.offered = crate::snapshot::offers(capabilities, EngineCapability::Avatars);
        self.loading();
    }

    /// The list is asked for: what changes from here on is newer than its answer.
    pub(crate) fn loading(&mut self) {
        self.newer_avatars.clear();
        self.newer_bindings.clear();
    }

    pub fn offered(&self) -> bool {
        self.offered
    }

    /// The engine's list replaces the library, except what changed since it was asked for. A
    /// binding it lists replaces the one held only when its revision is higher: the answer may
    /// have been read before an `avatar.changed` that has already been applied.
    pub fn adopt(&mut self, list: AvatarListResult) {
        self.requested.clear();
        let held = std::mem::replace(&mut self.avatars, list.avatars);
        let (newer, known) = (&self.newer_avatars, |id: &String| {
            held.iter().any(|avatar| avatar.avatar_id == *id)
        });
        // One that is newer and not held was removed.
        self.avatars
            .retain(|listed| !newer.contains(&listed.avatar_id) || known(&listed.avatar_id));
        for avatar in held {
            if self.newer_avatars.contains(&avatar.avatar_id) {
                self.put(avatar);
            }
        }
        let building: Vec<String> = (self.avatars.iter())
            .filter(|avatar| self.is_building(&avatar.avatar_id))
            .map(|avatar| avatar.avatar_id.clone())
            .collect();
        self.steps.retain(|id, _| building.contains(id));
        let mut held = std::mem::take(&mut self.bindings);
        self.bindings = list
            .bindings
            .into_iter()
            .filter_map(|listed| {
                let known = held.remove(&listed.workspace_id);
                // One that is newer and not held went with its workspace.
                if known.is_none() && self.newer_bindings.contains(&listed.workspace_id) {
                    return None;
                }
                let kept =
                    known.filter(|known| revision_exceeds(&known.revision, &listed.revision));
                Some((listed.workspace_id.clone(), kept.unwrap_or(listed)))
            })
            .collect();
        held.retain(|workspace_id, _| self.newer_bindings.contains(workspace_id));
        self.bindings.extend(held);
    }

    /// `avatar.build.progress`: what the engine is doing for `avatar_id` and how far. Heard late, after
    /// the avatar's build ended, it is no step of a build that runs.
    pub fn progress(&mut self, avatar_id: &str, step: BuildStep) {
        if self.is_building(avatar_id) {
            self.steps.insert(avatar_id.to_owned(), step);
        }
    }

    fn is_building(&self, avatar_id: &str) -> bool {
        self.avatar(avatar_id)
            .and_then(|avatar| avatar.build.as_ref())
            .is_some_and(|build| build.state == "building")
    }

    /// The last step the engine reported for `avatar_id`, while it is being built.
    pub fn step_of(&self, avatar_id: &str) -> Option<&BuildStep> {
        self.steps.get(avatar_id)
    }

    /// What a pane says in place of the face of `avatar_id`, which this device does not have.
    pub fn face_caption(&self, avatar_id: &str) -> String {
        let avatar = self.avatar(avatar_id);
        let build = avatar.and_then(|avatar| avatar.build.as_ref());
        face_caption(build, self.steps.get(avatar_id))
    }

    pub fn changed(&mut self, event: AvatarChangedEvent) {
        if event.removed == Some(true) {
            self.newer_avatars.insert(event.avatar_id.clone());
            self.avatars
                .retain(|avatar| avatar.avatar_id != event.avatar_id);
            self.steps.remove(&event.avatar_id);
            self.requested.remove(&event.avatar_id);
            return;
        }
        if let Some(avatar) = event.avatar {
            self.record_avatar(avatar);
        }
        if let Some(binding) = event.binding {
            self.record_binding(binding);
        }
    }

    /// An avatar the engine answered a call with, or announced: it replaces the one held.
    pub fn record_avatar(&mut self, avatar: Avatar) {
        self.newer_avatars.insert(avatar.avatar_id.clone());
        if avatar
            .build
            .as_ref()
            .is_none_or(|build| build.state != "building")
        {
            self.steps.remove(&avatar.avatar_id);
        }
        if lost_its_package(&avatar) {
            self.requested.remove(&avatar.avatar_id);
        }
        self.put(avatar);
    }

    /// The answer of a rename. An avatar removed while the answer was on its way stays removed.
    pub fn record_renamed(&mut self, avatar: Avatar) {
        let id = &avatar.avatar_id;
        if self.avatar(id).is_some() || !self.newer_avatars.contains(id) {
            self.record_avatar(avatar);
        }
    }

    fn put(&mut self, avatar: Avatar) {
        match self
            .avatars
            .iter_mut()
            .find(|known| known.avatar_id == avatar.avatar_id)
        {
            Some(known) => *known = avatar,
            None => self.avatars.push(avatar),
        }
    }

    /// A binding replaces the one held only when its revision is higher: an event replayed late
    /// must not undo what the client has read since.
    pub fn record_binding(&mut self, binding: AvatarBinding) {
        self.newer_bindings.insert(binding.workspace_id.clone());
        if self
            .bindings
            .get(&binding.workspace_id)
            .is_none_or(|held| revision_exceeds(&binding.revision, &held.revision))
        {
            self.bindings.insert(binding.workspace_id.clone(), binding);
        }
    }

    /// Every avatar of the library, oldest first.
    pub fn library(&self) -> &[Avatar] {
        &self.avatars
    }

    pub fn avatar(&self, avatar_id: &str) -> Option<&Avatar> {
        self.avatars
            .iter()
            .find(|avatar| avatar.avatar_id == avatar_id)
    }

    /// The binding of `workspace_id`, whatever pane shows it.
    pub fn binding_for(&self, workspace_id: &str) -> Option<&AvatarBinding> {
        self.bindings.get(workspace_id)
    }

    /// What a voice session of the avatar behind `pane` is made from: the speech-to-text provider
    /// and language the binding names, and its voice, else the avatar's own.
    pub fn voice_choice(&self, pane: &Pane) -> Option<AvatarVoiceChoice> {
        let binding = self.binding_of(pane)?;
        let own = self
            .avatars
            .iter()
            .find(|avatar| avatar.avatar_id == binding.avatar_id)
            .and_then(|avatar| avatar.voice.as_ref());
        let voice = binding.voice.as_ref().or(own);
        Some(AvatarVoiceChoice {
            hearing_provider: binding.hearing.as_ref().map(|h| h.provider_id.clone()),
            language: binding.hearing.as_ref().and_then(|h| h.language.clone()),
            voice_provider: voice.map(|v| v.provider_id.clone()),
            voice: voice.map(|v| v.voice_id.clone()),
        })
    }

    /// The avatars of open workspaces whose package is ready and has not been asked for yet: the
    /// ones this window draws and has to have the package of.
    pub fn wanted_packages(&mut self) -> Vec<Avatar> {
        let bound: HashSet<&str> = self
            .bindings
            .values()
            .map(|b| b.avatar_id.as_str())
            .collect();
        let mut wanted = Vec::new();
        for avatar in &self.avatars {
            let Some(hash) = avatar
                .build
                .as_ref()
                .filter(|build| build.state == "ready")
                .and_then(|build| build.package_hash.as_ref())
            else {
                continue;
            };
            if bound.contains(avatar.avatar_id.as_str())
                && self.requested.get(&avatar.avatar_id) != Some(hash)
            {
                self.requested
                    .insert(avatar.avatar_id.clone(), hash.clone());
                wanted.push(avatar.clone());
            }
        }
        wanted
    }

    /// The package of `avatar_id` was not brought: the next change of the avatar asks again.
    pub fn package_failed(&mut self, avatar_id: &str) {
        self.requested.remove(avatar_id);
    }

    /// The identifiers of the library.
    pub fn library_ids(&self) -> Vec<String> {
        self.avatars.iter().map(|a| a.avatar_id.clone()).collect()
    }

    /// The avatars whose face the engine is making again or could not make: it holds no package of
    /// them any more, so none is drawn here either.
    pub fn without_a_package(&self) -> impl Iterator<Item = &Avatar> {
        self.avatars
            .iter()
            .filter(|avatar| lost_its_package(avatar))
    }

    pub fn forget(&mut self, workspace_id: &str) {
        self.newer_bindings.insert(workspace_id.to_owned());
        self.bindings.remove(workspace_id);
    }

    /// The binding behind `pane` when it is its workspace's avatar pane: the chief agent pane of
    /// a workspace that has an avatar (contract 19, section 6).
    pub fn binding_of(&self, pane: &Pane) -> Option<&AvatarBinding> {
        is_chief_agent(pane)
            .then(|| self.bindings.get(&pane.workspace_id))
            .flatten()
    }
}

/// An agent pane that is its workspace's chief.
fn is_chief_agent(pane: &Pane) -> bool {
    pane.mode == PaneMode::Agent
        && pane
            .agent
            .as_ref()
            .is_some_and(|agent| agent.role == AgentPaneRole::Chief)
}

/// Revisions are decimal strings that grow without a limit: by length, then by digits.
fn revision_exceeds(a: &str, b: &str) -> bool {
    (a.len(), a) > (b.len(), b)
}

fn lost_its_package(avatar: &Avatar) -> bool {
    avatar
        .build
        .as_ref()
        .is_some_and(|build| build.state != "ready")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    use crate::testing::{avatar, binding};

    fn event(
        id: &str,
        avatar: Option<Avatar>,
        binding: Option<AvatarBinding>,
        removed: bool,
    ) -> AvatarChangedEvent {
        serde_json::from_value(json!({"eventId": "1", "at": "2026-12-05T10:00:00Z",
            "avatarId": id, "avatar": avatar, "workspaceId": binding.as_ref().map(|b| b.workspace_id.clone()),
            "binding": binding, "removed": removed.then_some(true)}))
        .unwrap()
    }

    fn pane(mode: &str, role: &str) -> Pane {
        let agent = json!({"harness": "claude", "version": "1", "fingerprint": "f", "options": [],
            "authMethods": [], "queue": [], "draft": false, "role": role});
        serde_json::from_value(
            json!({"paneId": "p", "workspaceId": "w", "name": "n", "cwd": "/",
            "mode": mode, "state": "idle", "source": "protocol", "confidence": 1.0, "phrase": "",
            "generation": 1, "cols": 80, "rows": 24, "record": true,
            "agent": (mode == "agent").then_some(agent)}),
        )
        .unwrap()
    }

    #[test]
    fn the_library_follows_the_events_and_keeps_the_newer_binding() {
        let mut avatars = Avatars::default();
        avatars.adopt(AvatarListResult {
            avatars: vec![avatar("a1", "Ada")],
            bindings: vec![binding("9", "nine")],
        });
        // Ten is higher than nine, though "10" sorts before "9" as text.
        avatars.changed(event("a1", None, Some(binding("10", "ten")), false));
        avatars.changed(event("a1", None, Some(binding("9", "late")), false));
        assert_eq!(avatars.bindings["w"].persona, "ten");
        avatars.changed(event("a2", Some(avatar("a2", "Bo")), None, false));
        avatars.changed(event("a1", Some(avatar("a1", "Ada Lovelace")), None, false));
        let names: Vec<_> = avatars.avatars.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["Ada Lovelace", "Bo"]);
        avatars.changed(event("a2", None, None, true));
        assert_eq!(avatars.avatars.len(), 1);
        avatars.forget("w");
        assert!(avatars.bindings.is_empty());
    }

    #[test]
    fn a_list_read_before_an_event_does_not_undo_it() {
        let mut avatars = Avatars::default();
        avatars.changed(event("a1", None, Some(binding("5", "five")), false));
        avatars.adopt(AvatarListResult {
            avatars: vec![],
            bindings: vec![binding("4", "four")],
        });
        assert_eq!(avatars.bindings["w"].persona, "five");
        avatars.adopt(AvatarListResult {
            avatars: vec![],
            bindings: vec![binding("6", "six")],
        });
        assert_eq!(avatars.bindings["w"].persona, "six");
    }

    #[test]
    fn a_binding_without_a_voice_speaks_with_the_voice_of_its_avatar() {
        let mut avatars = Avatars::default();
        let mut ada = avatar("a1", "Ada");
        ada.voice =
            serde_json::from_value(json!({"providerId": "kokoro", "voiceId": "af"})).unwrap();
        let mut own = binding("1", "");
        avatars.adopt(AvatarListResult {
            avatars: vec![ada],
            bindings: vec![own.clone()],
        });
        let chief = pane("agent", "chief");
        let choice = avatars.voice_choice(&chief).unwrap();
        assert_eq!(choice.voice_provider.as_deref(), Some("kokoro"));
        assert_eq!(choice.hearing_provider, None);
        own.voice =
            serde_json::from_value(json!({"providerId": "apple", "voiceId": "Samantha"})).unwrap();
        own.hearing =
            serde_json::from_value(json!({"providerId": "apple", "language": "pt-BR"})).unwrap();
        own.revision = "2".into();
        avatars.changed(event("a1", None, Some(own), false));
        let choice = avatars.voice_choice(&chief).unwrap();
        assert_eq!(choice.voice.as_deref(), Some("Samantha"));
        assert_eq!(choice.language.as_deref(), Some("pt-BR"));
    }

    #[test]
    fn an_avatar_pane_is_the_chief_agent_pane_of_a_workspace_that_has_an_avatar() {
        let mut avatars = Avatars::default();
        assert!(avatars.binding_of(&pane("agent", "chief")).is_none());
        avatars.adopt(AvatarListResult {
            avatars: vec![],
            bindings: vec![binding("1", "")],
        });
        assert!(avatars.binding_of(&pane("agent", "chief")).is_some());
        assert!(avatars.binding_of(&pane("agent", "worker")).is_none());
        assert!(avatars.binding_of(&pane("terminal", "chief")).is_none());
    }

    #[test]
    fn a_face_made_again_loses_its_package_and_is_fetched_when_it_is_ready() {
        let mut avatars = Avatars::default();
        let build = |state: &str, hash: Option<&str>| {
            serde_json::from_value(json!({"state": state, "packageHash": hash})).ok()
        };
        let mut ada = avatar("a1", "Ada");
        ada.build = build("ready", Some("h1"));
        avatars.adopt(AvatarListResult {
            avatars: vec![ada.clone(), avatar("a2", "Bo")],
            bindings: vec![binding("1", "")],
        });
        assert_eq!(avatars.without_a_package().count(), 0);
        assert_eq!(avatars.wanted_packages().len(), 1);
        assert!(avatars.wanted_packages().is_empty());

        for state in ["building", "failed"] {
            let mut next = ada.clone();
            next.build = build(state, None);
            avatars.changed(event("a1", Some(next), None, false));
            let lost: Vec<_> = avatars.without_a_package().map(|a| &a.avatar_id).collect();
            assert_eq!(lost, ["a1"], "{state}");
        }
        avatars.changed(event("a1", Some(ada), None, false));
        assert_eq!(avatars.wanted_packages().len(), 1);
    }
}
