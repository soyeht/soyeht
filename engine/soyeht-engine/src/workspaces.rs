use crate::{
    agents::preparation::prepare_off_lock,
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
    model,
    panes::{create_offload::FOLDER_LIMIT, folder_is_there},
    ports::StorePort,
};
use serde_json::{Value, json};
use soyeht_protocol::{Workspace, WorkspacePaneLayoutEnvelope, event, method};
use uuid::Uuid;

pub fn handles(method: &str) -> bool {
    matches!(
        method,
        method::WORKSPACE_CREATE
            | method::WORKSPACE_LAYOUT_SET
            | method::WORKSPACE_RENAME
            | method::WORKSPACE_CLOSE
            | method::WORKSPACE_FOCUS
            | method::PROJECT_TRUST_SET
    )
}

fn workspace_for_action(
    store: &impl StorePort,
    id: &str,
    new_name: Option<&str>,
) -> Result<Workspace> {
    let mut workspace = model::workspace(store, id)?;
    if let Some(name) = new_name {
        workspace.name = name.into();
    }
    Ok(workspace)
}

/// Stores `workspace`, and answers with it and the events that tell the clients of it and of the
/// trust of its folder.
pub(crate) fn insert(
    tx: &soyeht_store::database::Change<'_>,
    workspace: &Workspace,
    trust_events: Vec<(String, Value)>,
) -> soyeht_store::database::Result<(Value, Vec<(String, Value)>)> {
    tx.insert_workspace(workspace)?;
    let mut events = vec![(
        event::WORKSPACE_CREATED.into(),
        json!({"workspace":workspace}),
    )];
    events.extend(trust_events);
    Ok((json!({"workspace":workspace}), events))
}

impl Core {
    /// Open editor panes of `workspace_id` that are not in `excluding`.
    pub(crate) fn remaining_editor_panes<'a>(
        &'a self,
        workspace_id: &str,
        excluding: &[&str],
    ) -> Vec<&'a str> {
        self.panes
            .values()
            .filter(|p| {
                !p.stored.closed
                    && p.stored.pane.workspace_id == workspace_id
                    && p.stored.pane.mode == soyeht_protocol::PaneMode::Editor
                    && !excluding.contains(&p.stored.pane.pane_id.as_str())
            })
            .map(|p| p.stored.pane.pane_id.as_str())
            .collect()
    }

    pub(crate) fn workspace_after_closing_pane(
        &self,
        workspace_id: &str,
        pane_id: &str,
        replacement: Option<&str>,
    ) -> Result<Option<Workspace>> {
        let mut workspace = workspace_for_action(&self.store, workspace_id, None)?;
        let other_editors = match replacement {
            Some(id) => vec![id],
            None if self
                .panes
                .get(pane_id)
                .is_some_and(|p| p.stored.pane.mode == soyeht_protocol::PaneMode::Editor) =>
            {
                self.remaining_editor_panes(workspace_id, &[pane_id])
            }
            None => Vec::new(),
        };
        let Some(layout) =
            crate::workspace_layout::closing_pane(&workspace.layout, pane_id, &other_editors)
        else {
            return Ok(None);
        };
        workspace.layout = layout;
        Ok(Some(workspace))
    }

    pub(crate) fn prepare_pane_close_replacing(
        &self,
        saved: &mut model::StoredPane,
        replacement: Option<&str>,
        events: &mut Vec<(String, Value)>,
    ) -> Result<Option<Workspace>> {
        saved.closed = true;
        // A closed pane holds no one's size.
        saved.pane.sized_by = None;
        let workspace = self.workspace_after_closing_pane(
            &saved.pane.workspace_id,
            &saved.pane.pane_id,
            replacement,
        )?;
        events.push(model::pane_closed(
            &saved.pane.pane_id,
            &saved.pane.workspace_id,
        )?);
        if let Some(workspace) = &workspace {
            events.push((
                event::WORKSPACE_LAYOUT_UPDATED.into(),
                json!({"workspace":workspace}),
            ));
        }
        Ok(workspace)
    }

    pub fn workspace_request(
        &mut self,
        connection: &str,
        method: &str,
        params: &Value,
    ) -> Result<Value> {
        match method {
            method::WORKSPACE_LAYOUT_SET => self.workspace_layout_set(connection, params),
            method::PROJECT_TRUST_SET => self.project_trust_set(connection, params),
            method::WORKSPACE_RENAME | method::WORKSPACE_CLOSE | method::WORKSPACE_FOCUS => {
                self.workspace_edit(connection, method, params)
            }
            _ => Err(errors::invalid("Workspace method unavailable")),
        }
    }

    /// The folder is looked at off the Core lock: a disk that does not answer must not stall the
    /// other clients (ADR 0079).
    pub(crate) fn workspace_create(&self, connection: &str, params: &Value) -> Result<Outcome> {
        let path = errors::param_str(params, "path")?.to_owned();
        Ok(prepare_off_lock(
            self,
            connection,
            (method::WORKSPACE_CREATE, params),
            FOLDER_LIMIT,
            move |_| folder_is_there(&path),
            |core, connection, params, ()| {
                core.finish_workspace_create(connection, params)
                    .map(Outcome::Reply)
            },
        ))
    }

    fn finish_workspace_create(&mut self, connection: &str, params: &Value) -> Result<Value> {
        let path = errors::param_str(params, "path")?;
        let workspace = Workspace {
            workspace_id: Uuid::new_v4().to_string(),
            name: errors::param_str(params, "name")?.into(),
            path: path.into(),
            layout: json!({"panes":[]}),
        };
        // A folder the person answered before is told to the clients with its new workspace.
        let trust_events = self.project_trust_event_for(&workspace.workspace_id, path)?;
        let mutation = self.mutate(connection, method::WORKSPACE_CREATE, params, |tx| {
            insert(tx, &workspace, trust_events)
        })?;
        Ok(mutation.result)
    }

    pub fn workspace_edit(
        &mut self,
        connection: &str,
        method: &str,
        params: &Value,
    ) -> Result<Value> {
        let id = errors::param_str(params, "workspaceId")?;
        let new_name = if method == method::WORKSPACE_RENAME {
            Some(errors::param_str(params, "name")?)
        } else {
            None
        };
        let workspace = workspace_for_action(&self.store, id, new_name)?;
        if method == method::WORKSPACE_RENAME {
            return Ok(self
                .mutate(connection, method, params, |tx| {
                    tx.update_workspace(&workspace)?;
                    Ok((
                        json!({"workspace":workspace}),
                        vec![(
                            event::WORKSPACE_RENAMED.into(),
                            json!({"workspace":workspace}),
                        )],
                    ))
                })?
                .result);
        }
        if method == method::WORKSPACE_FOCUS {
            let scope = errors::invariant(
                self.clients.get(connection),
                "Workspace connection disappeared",
            )?
            .scope
            .clone();
            return Ok(self
                .mutate(connection, method, params, |tx| {
                    tx.focus_workspace(&scope, id)?;
                    Ok((json!({"workspaceId":id}), vec![]))
                })?
                .result);
        }
        self.workspace_close(connection, method, params, id)
    }

    fn workspace_close(
        &mut self,
        connection: &str,
        method: &str,
        params: &Value,
        id: &str,
    ) -> Result<Value> {
        // A pane a move holds is not closed by the way of its workspace either.
        for running in self.panes.values() {
            if running.stored.pane.workspace_id == id && !running.stored.closed {
                crate::moves::refuse_close(&running.stored.pane)?;
            }
        }
        let closed: Vec<_> = self
            .panes
            .values()
            .filter(|p| p.stored.pane.workspace_id == id && !p.stored.closed)
            .map(|p| p.stored.clone())
            .collect();
        let mut closing_agents = Vec::new();
        for pane in &closed {
            if self.agents.has(&pane.pane.pane_id) {
                let mut prepared = crate::agents::closing::prepare(
                    self,
                    &pane.pane.pane_id,
                    "returned: the pane closed",
                    true,
                )?;
                prepared.saved.closed = true;
                prepared.saved.pane.sized_by = None;
                closing_agents.push(prepared);
            }
        }
        // While the store still knows the folder of the workspace.
        for pane in &closed {
            self.settle_editor_pane_before_close(&pane.pane.pane_id);
        }
        let closed_events = closed
            .iter()
            .map(|p| model::pane_closed(&p.pane.pane_id, id))
            .collect::<Result<Vec<_>>>()?;
        let result = self
            .mutate(connection, method, params, |tx| {
                let mut events = Vec::new();
                let had_attention = !closing_agents.is_empty()
                    && soyeht_store::agents::attention_in_change(tx, id)?
                        .iter()
                        .any(|item| {
                            closing_agents
                                .iter()
                                .any(|agent| agent.saved.pane.pane_id == item.pane_id)
                        });
                for agent in &closing_agents {
                    crate::agents::closing::persist_with_workspace(tx, agent, &mut events)?;
                }
                if had_attention {
                    let items = soyeht_store::agents::attention_in_change(tx, id)?;
                    events.push(model::attention_changed(id, &items));
                }
                tx.close_workspace(id)?;
                events.extend(closed_events);
                events.push((event::WORKSPACE_CLOSED.into(), json!({"workspaceId":id})));
                Ok((json!({"workspaceId":id}), events))
            })?
            .result;
        self.workspace_roots.remove(id);
        // Their processes end together: ending them one after another is slow for a workspace of
        // dozens of terminals.
        let mut processes = Vec::with_capacity(closed.len());
        let mut failure = None;
        for agent in closing_agents {
            let (agent_processes, error) =
                crate::agents::closing::finish_with_workspace(self, agent);
            processes.extend(agent_processes);
            if let Some(error) = error {
                failure.get_or_insert(error);
            }
        }
        for pane in closed {
            let id = &pane.pane.pane_id;
            let released = errors::invariant(
                self.panes.get_mut(id),
                "Workspace pane disappeared after its close committed",
            )
            .map(|closing| {
                closing.stored.closed = true;
                closing.stored.pane.sized_by = None;
            })
            .and_then(|()| self.release_closed_pane(id));
            match released {
                Ok(process) => processes.push(process),
                // The later panes are released all the same; the first failure is returned.
                Err(error) => {
                    failure.get_or_insert(error);
                }
            }
        }
        crate::languages::parking::workspace_closed(self, id);
        // What was released ends even when a later pane fails: the close is committed.
        self.end_processes(processes);
        failure.map_or(Ok(result), Err)
    }

    pub fn workspace_layout_set(&mut self, connection: &str, params: &Value) -> Result<Value> {
        let id = errors::param_str(params, "workspaceId")?;
        let layout: WorkspacePaneLayoutEnvelope = serde_json::from_value(params["layout"].clone())
            .map_err(|_| errors::invalid("Workspace pane layout is invalid"))?;
        let mut workspace = workspace_for_action(&self.store, id, None)?;
        crate::workspace_layout::validate(
            id,
            &layout,
            self.panes
                .values()
                .filter(|pane| !pane.stored.closed)
                .map(|pane| pane.stored.pane.clone()),
        )
        .map_err(errors::invalid)?;
        workspace.layout = serde_json::to_value(layout)
            .map_err(|_| errors::internal("Workspace pane layout serialization failed"))?;
        Ok(self
            .mutate(connection, method::WORKSPACE_LAYOUT_SET, params, |tx| {
                tx.update_workspace(&workspace)?;
                Ok((
                    json!({"workspace":workspace}),
                    vec![(
                        event::WORKSPACE_LAYOUT_UPDATED.into(),
                        json!({"workspace":workspace}),
                    )],
                ))
            })?
            .result)
    }
}

#[cfg(test)]
mod agent_close_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ports::testing::MemoryStore;

    #[test]
    fn workspace_rule_reads_and_renames_through_the_store_port() {
        let mut store = MemoryStore::default();
        store.workspaces.insert(
            "workspace".into(),
            Workspace {
                workspace_id: "workspace".into(),
                name: "Before".into(),
                path: "/project".into(),
                layout: json!({"panes":[]}),
            },
        );

        let renamed = workspace_for_action(&store, "workspace", Some("After")).unwrap();
        assert_eq!(renamed.name, "After");
        assert_eq!(store.workspaces["workspace"].name, "Before");
        assert!(workspace_for_action(&store, "missing", None).is_err());
    }
}
