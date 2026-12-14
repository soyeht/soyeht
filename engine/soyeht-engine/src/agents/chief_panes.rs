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
    let now_ms = require_rate_left(core, chief)?;
    count_chief_open(core, chief, now_ms)
}

/// What `admit` would refuse now, counting nothing: a `task.create` that dispatches asks before it
/// stores the task, and its dispatch then counts the open.
pub(crate) fn require_room(core: &Core, chief: &str, workspace: &str) -> Result<()> {
    require_room_for_chief(core, workspace)?;
    require_rate_left(core, chief).map(|_| ())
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

/// Refuses with the time to wait when the chief's window is full, and answers the time it checked.
fn require_rate_left(core: &Core, chief: &str) -> Result<i64> {
    let now_ms = core.now_ms();
    let times = agents::message_times(
        &core.store,
        chief,
        method::AGENT_PANE_OPEN,
        window_start(now_ms),
    )
    .map_err(errors::storage)?;
    match message_retry_after(&times, now_ms) {
        Some(retry_after_sec) => Err(errors::rate_limited(
            "This chief has opened too many panes; wait before opening another",
            retry_after_sec,
        )),
        None => Ok(now_ms),
    }
}

fn window_start(now_ms: i64) -> i64 {
    now_ms.saturating_sub((limits::AGENT_MESSAGE_WINDOW_SEC as i64) * 1000)
}

/// Counts one open of the chief in the rate window of its messages (`agentMessagesPerWindow` in
/// `agentMessageWindowSec`), under a key of its own, and refuses with the time to wait when the
/// window is full. A call counts when it passed the checks that need no process, whether or
/// not the pane then opens: a loop of failing calls is as much a flood as one of working ones.
fn count_chief_open(core: &mut Core, chief: &str, now_ms: i64) -> Result<()> {
    let since_ms = window_start(now_ms);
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
