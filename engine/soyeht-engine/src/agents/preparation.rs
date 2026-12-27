//! Finding a harness's program and reading all of it for its digest take as long as the disk does,
//! so a request that starts one does it off the Core lock (ADR 0079).
//!
//! The request makes its checks, leaves the lock to prepare, and then runs again from the top with
//! what was prepared: whatever changed meanwhile refuses it as if it had come later. The digest and
//! the launch are always of one preparation, and nothing starts without one.

use crate::{
    core::Core,
    dispatch::{Outcome, uses_native_rpc_result},
    errors::Result,
    offload::Offload,
};
use serde_json::Value;
use soyeht_protocol::method;
use std::{path::Path, sync::Arc, time::Duration};

/// Longest a harness's program may take to be found and read, and the files it starts with to be
/// written, before the request that starts it fails.
const PREPARE_TIMEOUT: Duration = Duration::from_secs(30);

/// Runs `prepare` off the lock, with the engine's folder, and gives what it made to `then` under
/// it. A `prepare` that is late fails the request, and what it makes afterwards is dropped.
pub(crate) fn prepare_harness<T: Send + 'static>(
    core: &Core,
    connection: &str,
    method: &'static str,
    params: &Value,
    prepare: impl FnOnce(&Path) -> Result<T> + Send + 'static,
    then: impl FnOnce(&mut Core, &str, &Value, T) -> Result<Outcome> + Send + 'static,
) -> Outcome {
    let limit = ("Harness start timed out", PREPARE_TIMEOUT);
    prepare_off_lock(core, connection, (method, params), limit, prepare, then)
}

/// [`prepare_harness`] for any `request` whose preparation is late after `limit`, which says so.
pub(crate) fn prepare_off_lock<T: Send + 'static>(
    core: &Core,
    connection: &str,
    (method, params): (&'static str, &Value),
    (late, limit): (&'static str, Duration),
    prepare: impl FnOnce(&Path) -> Result<T> + Send + 'static,
    then: impl FnOnce(&mut Core, &str, &Value, T) -> Result<Outcome> + Send + 'static,
) -> Outcome {
    let (directory, hooks) = (core.directory.clone(), Arc::clone(&core.hooks));
    let (connection, params) = (connection.to_owned(), params.clone());
    Outcome::Offload(Offload::new(
        late,
        limit,
        move || {
            hooks.before_disk_work(method);
            prepare(&directory)
        },
        move |core, prepared| {
            // The same request may have made its change while this one prepared. It is answered
            // before anything, such as the folder of a session, is made for it. A harness switch
            // and a task dispatch look for their own repeat, which goes on with what the first
            // left to do.
            if !uses_native_rpc_result(method)
                && method != method::TASK_DISPATCH
                && let Some(result) = core.repeated_mutation(&connection, method, &params)?
            {
                return Ok(Outcome::Reply(result));
            }
            then(core, &connection, &params, prepared?)
        },
    ))
}

#[cfg(test)]
mod tests;
