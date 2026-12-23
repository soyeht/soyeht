//! Who asked for a change: what the store records with it, so that a repeat of the request gets its
//! answer. A request that ends after its connection may be gone takes this while it is there.

use crate::{
    core::Core,
    errors::{self, Result},
    ports::StorePort,
};
use serde_json::Value;
use soyeht_store::database::{Change, Mutation, Store};

pub(crate) struct Caller {
    scope: String,
    key: String,
    fingerprint: String,
    actor: Value,
}

impl Caller {
    pub(crate) fn of(core: &Core, connection: &str, method: &str, params: &Value) -> Result<Self> {
        let client = core
            .clients
            .get(connection)
            .ok_or_else(|| errors::unauthorized("Connection not found"))?;
        Ok(Self {
            scope: client.scope.clone(),
            actor: core.actor_json(connection)?,
            key: params["idempotencyKey"]
                .as_str()
                .ok_or_else(|| errors::invalid("Missing idempotency key"))?
                .to_owned(),
            fingerprint: crate::auth::call_fingerprint(method, params),
        })
    }

    /// Makes `change` in the store under this request's key: a repeat gets the stored answer.
    pub(crate) fn mutate<F>(&self, store: &mut Store, change: F) -> Result<Mutation>
    where
        F: FnOnce(&Change<'_>) -> soyeht_store::database::Result<(Value, Vec<(String, Value)>)>,
    {
        StorePort::mutate_as(
            store,
            &self.scope,
            &self.key,
            &self.fingerprint,
            Some(&self.actor),
            change,
        )
        .map_err(errors::storage)
    }

    /// Whether `other` is the same request sent again. The same key on another request is refused.
    pub(crate) fn repeats(&self, other: &Self) -> Result<bool> {
        if (&self.scope, &self.key) != (&other.scope, &other.key) {
            return Ok(false);
        }
        if self.fingerprint != other.fingerprint {
            return Err(errors::idempotency_conflict(
                "Idempotency key belongs to another mutation",
            ));
        }
        Ok(true)
    }
}
