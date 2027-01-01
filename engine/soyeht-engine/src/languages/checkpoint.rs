//! What of a language server is stored. The store takes a bounded checkpoint, and what a server says
//! (a long message that has come in part, the diagnostics of many files, its answers) can be more.
//! Then it is stored without that and marked: an engine that starts again cannot go on reading the
//! process, so it starts the server again. Nothing is lost while this engine runs.

use super::state::{Completed, Server};
use crate::errors::{self, Result};
use serde_json::{Value, json};
use soyeht_lsp::Decoder;
use soyeht_protocol::limits;
use std::collections::BTreeMap;

pub(super) fn payload(server: &Server) -> Result<Value> {
    let failed = |_| errors::internal("Language server checkpoint is invalid");
    let mut payload = serde_json::to_value(server).map_err(failed)?;
    if serde_json::to_vec(&payload).map_err(failed)?.len() > limits::JSON_BYTES {
        payload["decoder"] = serde_json::to_value(Decoder::default()).map_err(failed)?;
        payload["diagnostics"] = json!({});
        if let Some(requests) = payload["requests"].as_object_mut() {
            requests.retain(|context, _| !server.completed.contains_key(context));
        }
        payload["completed"] = json!(BTreeMap::<String, Completed>::new());
        payload["completed_order"] = json!([]);
        payload["cut"] = json!(true);
    }
    Ok(payload)
}
