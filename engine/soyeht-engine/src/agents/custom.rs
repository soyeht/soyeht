use super::registry;
use crate::{
    core::Core,
    errors::{self, Result},
};
use serde_json::{Value, json};
use soyeht_protocol::{
    HarnessCustomCreateParams, HarnessCustomListResult, HarnessCustomRemoveParams,
    HarnessCustomRemoveResult, HarnessCustomUpdateParams, method,
};

impl Core {
    fn harness_is_bound(&self, harness: &str) -> Result<bool> {
        let in_pane = self.panes.values().any(|pane| {
            !pane.stored.closed
                && (pane
                    .stored
                    .pane
                    .agent
                    .as_ref()
                    .is_some_and(|agent| agent.harness == harness)
                    || self
                        .agents
                        .get(&pane.stored.pane.pane_id)
                        .and_then(|running| running.state.harness_switch.as_ref())
                        .is_some_and(|switch| switch.to_harness == harness))
        });
        if in_pane {
            return Ok(true);
        }
        let bindings = soyeht_store::avatars::bindings(&self.store).map_err(errors::storage)?;
        Ok(bindings.iter().any(|binding| binding.harness == harness))
    }

    fn commit_harness_file_mutation(
        &mut self,
        connection: &str,
        method: &str,
        params: &Value,
        result: Value,
    ) -> Result<Value> {
        // The file has changed already, whatever the commit answers.
        self.agents.catalog_changed();
        let result = self
            .mutate(connection, method, params, |_| {
                Ok((result.clone(), Vec::new()))
            })?
            .result;
        Ok(result)
    }

    fn create_custom_harness(&mut self, connection: &str, params: &Value) -> Result<Value> {
        if let Some(result) =
            self.repeated_mutation(connection, method::HARNESS_CUSTOM_CREATE, params)?
        {
            return Ok(result);
        }
        let parsed: HarnessCustomCreateParams = serde_json::from_value(params.clone())
            .map_err(|_| errors::invalid("Invalid custom harness parameters"))?;
        let harness = registry::create_custom(&self.directory, parsed.harness)?;
        self.commit_harness_file_mutation(
            connection,
            method::HARNESS_CUSTOM_CREATE,
            params,
            json!({"harness":harness}),
        )
    }

    fn update_custom_harness(&mut self, connection: &str, params: &Value) -> Result<Value> {
        if let Some(result) =
            self.repeated_mutation(connection, method::HARNESS_CUSTOM_UPDATE, params)?
        {
            return Ok(result);
        }
        let parsed: HarnessCustomUpdateParams = serde_json::from_value(params.clone())
            .map_err(|_| errors::invalid("Invalid custom harness parameters"))?;
        if self.harness_is_bound(&parsed.harness.id)? {
            return Err(errors::pane_busy(
                "Close panes using this harness before editing it",
            ));
        }
        let harness = registry::update_custom(&self.directory, parsed.harness)?;
        self.commit_harness_file_mutation(
            connection,
            method::HARNESS_CUSTOM_UPDATE,
            params,
            json!({"harness":harness}),
        )
    }

    fn remove_custom_harness(&mut self, connection: &str, params: &Value) -> Result<Value> {
        if let Some(result) =
            self.repeated_mutation(connection, method::HARNESS_CUSTOM_REMOVE, params)?
        {
            return Ok(result);
        }
        let parsed: HarnessCustomRemoveParams = serde_json::from_value(params.clone())
            .map_err(|_| errors::invalid("Invalid custom harness parameters"))?;
        if self.harness_is_bound(&parsed.harness_id)? {
            return Err(errors::pane_busy(
                "Close panes using this harness before removing it",
            ));
        }
        let removed = registry::remove_custom(&self.directory, &parsed.harness_id)?;
        let result = HarnessCustomRemoveResult {
            harness_id: parsed.harness_id,
            removed,
        };
        self.commit_harness_file_mutation(
            connection,
            method::HARNESS_CUSTOM_REMOVE,
            params,
            json!(result),
        )
    }

    pub fn agent_custom_harness(
        &mut self,
        connection: &str,
        method: &str,
        params: &Value,
    ) -> Result<Value> {
        match method {
            method::HARNESS_CUSTOM_LIST => Ok(json!(HarnessCustomListResult {
                items: registry::custom_launches(&self.directory)?,
            })),
            method::HARNESS_CUSTOM_CREATE => self.create_custom_harness(connection, params),
            method::HARNESS_CUSTOM_UPDATE => self.update_custom_harness(connection, params),
            method::HARNESS_CUSTOM_REMOVE => self.remove_custom_harness(connection, params),
            _ => Err(errors::invalid("Unknown custom harness method")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_commit_that_fails_still_says_that_the_harness_file_changed() {
        let (mut core, directory) = crate::test_panes::core_with_agent(&[]);
        let before = core.agents.catalog_epoch();
        let unknown = "a connection the engine does not know";
        let method = method::HARNESS_CUSTOM_CREATE;
        let answer = core.commit_harness_file_mutation(unknown, method, &json!({}), json!({}));
        assert!(answer.is_err());
        assert_ne!(core.agents.catalog_epoch(), before);
        crate::test_paths::remove_after(core, directory);
    }

    #[test]
    fn custom_harness_removal_is_refused_while_in_use_by_switch_or_avatar() {
        let (mut core, directory) = crate::test_panes::core_with_agent(&[]);
        let (conn, _rx) = crate::test_panes::human_client(&mut core);
        core.clients.get_mut(&conn).unwrap().scope = "local:test".into();
        let ws = core.panes["agent"].stored.pane.workspace_id.clone();
        let harness = serde_json::from_value(json!({
            "id":"custom.bound","name":"Bound","command":std::env::current_exe().unwrap(),
            "args":[],"version":"1"
        }))
        .unwrap();
        registry::create_custom(&core.directory, harness).unwrap();
        let remove = |core: &mut Core, key: &str| {
            core.agent_custom_harness(
                &conn,
                method::HARNESS_CUSTOM_REMOVE,
                &json!({"harnessId": "custom.bound", "idempotencyKey": key}),
            )
        };
        core.agents.get_mut("agent").unwrap().state.harness_switch =
            serde_json::from_value(json!({
                "user":{"scope":"local:test","key":"sw"},"from_harness":"fake",
                "to_harness":"custom.bound","to_name":"Bound","candidate_instance_key":"cand",
                "previous_queue_paused":false
            }))
            .unwrap();
        assert!(remove(&mut core, "rm-1").is_err());
        core.agents.get_mut("agent").unwrap().state.harness_switch = None;
        let avatar: soyeht_protocol::Avatar = serde_json::from_value(json!({
            "avatarId":"av-1","name":"Chief","kind":"uploaded","sourceHash":"a".repeat(64),
            "createdAt":"2026-01-01T00:00:00Z"
        }))
        .unwrap();
        let binding: soyeht_protocol::AvatarBinding = serde_json::from_value(json!({
            "workspaceId":ws,"avatarId":"av-1","harness":"custom.bound","persona":"","revision":"1"
        }))
        .unwrap();
        soyeht_store::database::Store::mutate(&mut core.store, "t", "av", "av", |tx| {
            soyeht_store::avatars::insert_in(tx, &avatar)?;
            soyeht_store::avatars::bind_in(tx, &binding)?;
            Ok((json!({}), Vec::new()))
        })
        .unwrap();
        assert!(remove(&mut core, "rm-2").is_err());
        core.workspace_edit(
            &conn,
            method::WORKSPACE_CLOSE,
            &json!({"workspaceId": ws, "idempotencyKey": "close-ws"}),
        )
        .unwrap();
        assert_eq!(remove(&mut core, "rm-3").unwrap()["removed"], true);
        assert_eq!(remove(&mut core, "rm-4").unwrap()["removed"], false);
        crate::test_paths::remove_after(core, directory);
    }
}
