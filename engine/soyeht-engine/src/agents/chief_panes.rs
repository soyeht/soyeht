//! The checks every way a chief makes a pane shares (ADR 0182, contract 23): `agent.pane.open` and a
//! task it dispatches (`task.dispatch`, or `task.create` with `dispatch`). A chief may fill a
//! workspace only to a ceiling, and may make only a few panes a minute, whichever door it uses.

use super::methods::message_retry_after;
use crate::{
    core::Core,
    errors::{self, Result},
    ports::StorePort,
};
use serde_json::json;
use soyeht_protocol::{limits, method};
use soyeht_store::agents;
use uuid::Uuid;

/// Lets the chief `chief` make one more pane in `workspace`, or refuses: the workspace is full, or
/// the chief has made too many panes in the window. The count is the chief's own, under one key
/// for both doors, so opening and dispatching share the few a minute.
pub(crate) fn admit(core: &mut Core, chief: &str, workspace: &str) -> Result<()> {
    require_room_for_chief(core, workspace)?;
    count_chief_open(core, chief)
}

/// Refuses the open while the workspace holds as many panes as a chief may fill it to.
fn require_room_for_chief(core: &Core, workspace: &str) -> Result<()> {
    let open = core
        .panes
        .values()
        .filter(|running| !running.stored.closed && running.stored.pane.workspace_id == workspace)
        .count();
    if open >= limits::CHIEF_OPEN_PANES_CEILING {
        return Err(errors::invalid("Workspace pane limit reached"));
    }
    Ok(())
}

/// Counts one open of the chief in the rate window of its messages (`agentMessagesPerWindow` in
/// `agentMessageWindowSec`), under a key of its own, and refuses with the time to wait when the
/// window is full. A call counts when it passed the checks that need no process, whether or
/// not the pane then opens: a loop of failing calls is as much a flood as one of working ones.
fn count_chief_open(core: &mut Core, chief: &str) -> Result<()> {
    let now_ms = core.now_ms();
    let since_ms = now_ms.saturating_sub((limits::AGENT_MESSAGE_WINDOW_SEC as i64) * 1000);
    let times = agents::message_times(&core.store, chief, method::AGENT_PANE_OPEN, since_ms)
        .map_err(errors::storage)?;
    if let Some(retry_after_sec) = message_retry_after(&times, now_ms) {
        return Err(errors::rate_limited(
            "This chief has opened too many panes; wait before opening another",
            retry_after_sec,
        ));
    }
    StorePort::mutate(
        &mut core.store,
        "engine",
        &Uuid::new_v4().to_string(),
        "chief-pane-open-rate",
        |tx| {
            agents::record_message(tx, chief, method::AGENT_PANE_OPEN, now_ms, since_ms)?;
            Ok((json!({}), Vec::new()))
        },
    )
    .map_err(errors::storage)?;
    Ok(())
}
