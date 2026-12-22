use crate::{
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
    model::{self, Waiter},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use soyeht_protocol::{RpcError, method};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserOperation {
    pub scope: String,
    pub key: String,
}

pub struct Completion {
    pub user: UserOperation,
    pub result: std::result::Result<Value, RpcError>,
}

impl Completion {
    pub fn stored(&self) -> Value {
        match &self.result {
            Ok(value) => value.clone(),
            Err(error) => json!({"_nativeError":error}),
        }
    }
}

impl Core {
    /// The reply that carries `result`, or for a method the harness itself answers, the wait for
    /// its answer.
    pub(crate) fn answered(
        &mut self,
        connection: &str,
        request_id: Value,
        method: &str,
        params: &Value,
        result: Value,
    ) -> Result<Outcome> {
        if matches!(
            method,
            method::PANE_CONFIG_SET | method::PANE_HARNESS_SWITCH
        ) {
            return self.native_rpc_result(connection, request_id, method, params, result);
        }
        Ok(Outcome::Reply(result))
    }

    fn native_rpc_result(
        &mut self,
        connection: &str,
        id: Value,
        method: &str,
        params: &Value,
        value: Value,
    ) -> Result<Outcome> {
        if let Some(error) = value.get("_nativeError") {
            let error = serde_json::from_value::<RpcError>(error.clone())
                .map_err(|_| errors::internal("Invalid stored native response"))?;
            return Err(errors::Error::RecordedRpc(error));
        }
        if value.get("_nativePending").is_none() {
            return Ok(Outcome::Reply(value));
        }
        let scope = self.clients[connection].scope.clone();
        let key = errors::param_str(params, "idempotencyKey")?.to_owned();
        self.agents.wait_for_native(
            scope,
            key,
            Waiter {
                connection: connection.into(),
                request_id: id,
                method: method.into(),
            },
        )?;
        Ok(Outcome::Queued)
    }

    pub fn publish_native_completion(&mut self, completion: &Completion) -> Result<()> {
        let waiters = self
            .agents
            .take_native_waiters(&completion.user.scope, &completion.user.key);
        for waiter in waiters {
            if let Some(client) = self
                .clients
                .get(&waiter.connection)
                .filter(|client| client.scope == completion.user.scope && client.actor.is_some())
            {
                let frame = match &completion.result {
                    Ok(value) => model::response(&waiter.method, waiter.request_id, value.clone())?,
                    Err(error) => model::failure(waiter.request_id, error.clone())?,
                };
                client.outbox.send(frame);
            }
        }
        Ok(())
    }
}
