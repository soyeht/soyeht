//! The typed engine state a fresh connection starts from. The pages themselves are put
//! together by the shared protocol crate; this reads the sections the desktop client uses.

use crate::{Error, Result};
use serde_json::Value;
use soyeht_protocol::{
    ClientFocus, Device, EngineCapability, FileDocument, MoveInfo, Pane, ProjectTrustEntry,
    SnapshotSection, Workspace, WritingDocument, snapshot,
};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Snapshot {
    pub workspaces: Vec<Workspace>,
    pub panes: Vec<Pane>,
    pub focus: Option<ClientFocus>,
    /// The requests agents are waiting on (permissions), as the engine lists them.
    pub requests: Vec<Value>,
    /// The loops of the panes: each entry names its pane and holds the loop.
    pub loops: Vec<Value>,
    /// The tasks of every workspace.
    pub tasks: Vec<Value>,
    /// What needs the person, as the engine lists it.
    pub attention: Vec<Value>,
    /// The files open in editor panes and in writing panes.
    pub files: Vec<FileDocument>,
    /// The documents open in writing panes: what a writing document has besides its file.
    pub writing: Vec<WritingDocument>,
    /// Whether the person trusts the folder of each open workspace.
    pub trust: Vec<ProjectTrustEntry>,
    /// The devices paired with this computer.
    pub devices: Vec<Device>,
    /// The moves of sessions that are not final.
    pub moves: Vec<MoveInfo>,
    /// What the engine offers, by the names it gives (`pairing-code` among them).
    pub capabilities: Vec<Value>,
    /// The event cursor to subscribe from.
    pub cursor: u64,
}

/// Whether the engine's capabilities, as its snapshot lists them, include `capability`.
pub fn offers(capabilities: &[Value], capability: EngineCapability) -> bool {
    serde_json::to_value(capability).is_ok_and(|offered| capabilities.contains(&offered))
}

impl Snapshot {
    pub fn from_pages(mut pages: snapshot::Snapshot) -> Result<Self> {
        let cursor = pages
            .metadata
            .cursor
            .parse()
            .map_err(|_| Error::Invalid("snapshot cursor is not a decimal"))?;
        Ok(Self {
            workspaces: decode(pages.take(&SnapshotSection::Workspaces))?,
            panes: decode(pages.take(&SnapshotSection::Panes))?,
            requests: pages.take(&SnapshotSection::Requests),
            loops: pages.take(&SnapshotSection::Loops),
            tasks: pages.take(&SnapshotSection::Tasks),
            attention: pages.take(&SnapshotSection::Attention),
            files: decode(pages.take(&SnapshotSection::Files))?,
            writing: decode(pages.take(&SnapshotSection::Writing))?,
            trust: decode(pages.take(&SnapshotSection::Trust))?,
            devices: decode(pages.take(&SnapshotSection::Devices))?,
            moves: decode(pages.take(&SnapshotSection::Moves))?,
            capabilities: pages.take(&SnapshotSection::Capabilities),
            focus: pages.metadata.focus,
            cursor,
        })
    }
}

fn decode<T: serde::de::DeserializeOwned>(items: Vec<Value>) -> Result<Vec<T>> {
    items
        .into_iter()
        .map(|item| serde_json::from_value(item).map_err(Error::from))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{pane_json, workspace_json};
    use serde_json::json;
    use soyeht_protocol::{ProjectTrust, snapshot::SnapshotAssembler};

    fn pages(cursor: &str) -> snapshot::Snapshot {
        pages_with(cursor, &[])
    }

    /// The workspace and pane sections, and then `extra` sections.
    fn pages_with(cursor: &str, extra: &[(&str, Value)]) -> snapshot::Snapshot {
        let mut assembler = SnapshotAssembler::default();
        let mut sections = vec![
            ("workspaces", json!([workspace_json("w1")])),
            ("panes", json!([pane_json("p1", "w1", "terminal")])),
        ];
        sections.extend(extra.iter().cloned());
        let of = sections.len();
        for (index, (section, data)) in sections.into_iter().enumerate() {
            let part = serde_json::from_value(json!({
                "snapshotId": "s", "index": index, "of": of, "section": section, "data": data
            }))
            .unwrap();
            assembler.push(part).unwrap();
        }
        let result = serde_json::from_value(json!({
            "snapshotId": "s", "cursor": cursor, "parts": of
        }))
        .unwrap();
        assembler.finish(result).unwrap()
    }

    #[test]
    fn typed_state_comes_from_the_workspace_and_pane_sections() {
        let snapshot = Snapshot::from_pages(pages("41")).unwrap();
        assert_eq!(snapshot.cursor, 41);
        assert_eq!(snapshot.workspaces[0].workspace_id, "w1");
        assert_eq!(snapshot.panes[0].pane_id, "p1");
    }

    #[test]
    fn the_trust_section_lists_the_trust_of_each_open_workspace() {
        let trust = json!([{"workspaceId": "w1", "trust": "undecided"}]);
        let snapshot = Snapshot::from_pages(pages_with("1", &[("trust", trust)])).unwrap();
        assert_eq!(
            snapshot.trust,
            vec![ProjectTrustEntry {
                workspace_id: "w1".into(),
                trust: ProjectTrust::Undecided
            }]
        );
        assert!(Snapshot::from_pages(pages("1")).unwrap().trust.is_empty());
    }

    #[test]
    fn a_trust_the_contract_does_not_have_is_refused() {
        let trust = json!([{"workspaceId": "w1", "trust": "maybe"}]);
        assert!(Snapshot::from_pages(pages_with("1", &[("trust", trust)])).is_err());
    }

    #[test]
    fn a_cursor_that_is_not_a_decimal_is_refused() {
        assert!(Snapshot::from_pages(pages("x")).is_err());
    }
}
