//! What the engine says of the avatars (contract 19): the library, and the avatar each open
//! workspace has. The engine keeps the answer (`avatar.list` when a connection begins,
//! `avatar.changed` after); this replica only holds it. A workspace's avatar pane is its chief
//! agent pane, when the workspace has an avatar.

use soyeht_protocol::{
    AgentPaneRole, Avatar, AvatarBinding, AvatarChangedEvent, AvatarListResult, Pane, PaneMode,
};
use std::collections::HashMap;

#[derive(Debug, Clone, Default)]
pub struct Avatars {
    /// Every avatar of the library, oldest first.
    avatars: Vec<Avatar>,
    /// The binding of each open workspace that has an avatar, by workspace.
    bindings: HashMap<String, AvatarBinding>,
}

impl Avatars {
    /// The engine's list on a new connection replaces whatever was known.
    pub fn adopt(&mut self, list: AvatarListResult) {
        self.avatars = list.avatars;
        self.bindings = list
            .bindings
            .into_iter()
            .map(|binding| (binding.workspace_id.clone(), binding))
            .collect();
    }

    pub fn changed(&mut self, event: AvatarChangedEvent) {
        if event.removed == Some(true) {
            self.avatars
                .retain(|avatar| avatar.avatar_id != event.avatar_id);
            return;
        }
        if let Some(avatar) = event.avatar {
            match self
                .avatars
                .iter_mut()
                .find(|known| known.avatar_id == avatar.avatar_id)
            {
                Some(known) => *known = avatar,
                None => self.avatars.push(avatar),
            }
        }
        // A binding replaces the one held only when its revision is higher: an event replayed
        // late must not undo what the client has read since.
        if let Some(binding) = event.binding
            && self
                .bindings
                .get(&binding.workspace_id)
                .is_none_or(|held| revision_exceeds(&binding.revision, &held.revision))
        {
            self.bindings.insert(binding.workspace_id.clone(), binding);
        }
    }

    pub fn forget(&mut self, workspace_id: &str) {
        self.bindings.remove(workspace_id);
    }

    pub fn avatar(&self, avatar_id: &str) -> Option<&Avatar> {
        self.avatars
            .iter()
            .find(|avatar| avatar.avatar_id == avatar_id)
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn avatar(id: &str, name: &str) -> Avatar {
        serde_json::from_value(json!({"avatarId": id, "name": name, "kind": "uploaded",
            "sourceHash": "0".repeat(64), "createdAt": "2026-12-05T10:00:00Z"}))
        .unwrap()
    }

    fn binding(revision: &str, persona: &str) -> AvatarBinding {
        serde_json::from_value(
            json!({"workspaceId": "w", "avatarId": "a1", "harness": "claude",
            "persona": persona, "revision": revision}),
        )
        .unwrap()
    }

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
        assert!(avatars.avatar("a2").is_none());
        avatars.forget("w");
        assert!(avatars.bindings.is_empty());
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
}
