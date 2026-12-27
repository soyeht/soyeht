//! Off-lock directory checks for `pane.create` (ADR 0079).

use super::{Prepared, agent_harness, process_directory};
use crate::{
    agents::preparation::{prepare_harness, prepare_off_lock},
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
    model,
};
use serde_json::Value;
use soyeht_protocol::{PaneCreateParams, limits, method};
use std::{path::Path, time::Duration};

/// How long the folder of a new workspace or pane may take to be looked at, and what is said then.
pub(crate) const FOLDER_LIMIT: (&str, Duration) = (
    "The folder did not answer in time",
    Duration::from_secs(limits::FOLDER_LIST_TIMEOUT_SEC as u64),
);

/// The folder the pane is asked for in, or its workspace's; nothing looks at the disk here.
fn requested_directory(core: &Core, create: &PaneCreateParams) -> Result<String> {
    let workspace = model::workspace(&core.store, &create.workspace_id)?;
    let requested = create.cwd.as_deref().unwrap_or(&workspace.path);
    if !Path::new(requested).is_absolute() {
        return Err(errors::invalid("Pane directory must exist and be absolute"));
    }
    Ok(requested.to_owned())
}

/// `pane.create` of an agent: its folder and its harness are looked at off the lock.
pub(super) fn agent(
    core: &Core,
    connection: &str,
    params: &Value,
    create: PaneCreateParams,
) -> Result<Outcome> {
    let harness = agent_harness(&create)?.to_owned();
    let requested = requested_directory(core, &create)?;
    Ok(prepare_harness(
        core,
        connection,
        method::PANE_CREATE,
        params,
        move |directory| {
            let cwd = process_directory(&requested)?;
            let prepared = crate::agents::registry::prepare(directory, &harness)?;
            Ok(Prepared::Agent(prepared, Some(cwd)))
        },
        move |core, connection, params, prepared| {
            let request = (method::PANE_CREATE, params);
            core.create_process_pane(connection, request, &create, prepared, None)
        },
    ))
}

/// `pane.create` of a plain shell: its folder is looked at off the lock.
pub(super) fn shell(
    core: &Core,
    connection: &str,
    params: &Value,
    create: PaneCreateParams,
) -> Result<Outcome> {
    let requested = requested_directory(core, &create)?;
    Ok(prepare_off_lock(
        core,
        connection,
        (method::PANE_CREATE, params),
        FOLDER_LIMIT,
        move |_| process_directory(&requested),
        move |core, connection, params, cwd| {
            let request = (method::PANE_CREATE, params);
            core.create_process_pane(
                connection,
                request,
                &create,
                Prepared::Shell(Some(cwd)),
                None,
            )
        },
    ))
}
