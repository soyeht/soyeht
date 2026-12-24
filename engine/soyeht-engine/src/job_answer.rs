//! What a job of the engine ends with, for the requests that wait for it. The job belongs to the
//! engine and not to a request: it goes on when nobody waits any more.

use crate::errors::{self, Error, Result};
use serde_json::Value;
use soyeht_protocol::RpcError;
use std::{
    sync::{Arc, OnceLock},
    time::Duration,
};

/// How much longer than its own wait a request may take before it is answered late: the wait ends
/// first and says what happened.
pub(crate) const WAIT_SLACK: Duration = Duration::from_secs(1);

/// The first answer stands.
#[derive(Clone, Default)]
pub(crate) struct Answer(Arc<OnceLock<std::result::Result<Value, RpcError>>>);

impl Answer {
    pub(crate) fn give(&self, result: Result<Value>) {
        self.0.get_or_init(|| result.map_err(errors::wire));
    }

    pub(crate) fn given(&self) -> Option<Result<Value>> {
        let given = self.0.get()?.clone();
        Some(given.map_err(Error::RecordedRpc))
    }
}
