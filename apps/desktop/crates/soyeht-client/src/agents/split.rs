//! What a split of a pane opens.

use crate::{Command, state::State};

impl State {
    /// The request that opens what a split of `pane_id` makes, as the Mac's `PaneSplitPolicy`
    /// says. In the Web place, which shows web panes alone (`web_place`), a web pane: private if
    /// `pane_id` is, at its address unless that is a project's file shown as a page. Elsewhere a
    /// pane of the same kind (an agent of its harness, else a terminal) in the folder it is in.
    pub fn split_request(
        &self,
        pane_id: &str,
        workspace_id: String,
        web_place: bool,
        ticket: u64,
    ) -> Command {
        let pane = self.pane(pane_id);
        if web_place {
            return Command::OpenWeb {
                workspace_id,
                url: pane
                    .filter(|pane| pane.project_path.is_none())
                    .and_then(|pane| pane.url.clone()),
                incognito: pane.is_some_and(|pane| pane.incognito == Some(true)),
                ticket,
            };
        }
        let harness = pane.and_then(|pane| pane.agent.as_ref().map(|agent| agent.harness.clone()));
        let cwd = pane
            .map(|pane| pane.cwd.clone())
            .filter(|cwd| !cwd.is_empty());
        self.open_pane_request(workspace_id, harness, cwd, ticket)
    }
}
