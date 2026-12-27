//! The size rule of contract 28, part 6: a phone that shows the raw terminal sizes the pane to
//! itself at a size it can read, the engine records who did it and the size to go back to, and
//! the pane goes back when the person returns to the computer, the phone leaves terminal mode
//! or the phone is gone. The grid is never scaled: the pane changes size, so the program draws
//! for the screen that shows it.

use crate::{
    core::{Core, persist_pane},
    errors::{self, Result},
    model::{self, Connected, StoredPane},
    ports::StorePort,
};
use serde_json::{Value, json};
use soyeht_protocol::{
    Device, Pane, PaneMode, PaneSizeClaimResult, PaneSizeReleaseResult, PaneSizedBy, limits, method,
};

/// `pane.resize` of a pane: while a device holds the size, anyone else's size is the one to go
/// back to, and the pane keeps the holder's. The answer is the size the pane has.
pub(crate) fn resize(
    core: &Core,
    connection: &str,
    pane: &mut Pane,
    params: &Value,
) -> Result<Value> {
    let (cols, rows) = (cells(params, "cols")?, cells(params, "rows")?);
    let asker = device_of(core, connection);
    match pane.sized_by.as_mut() {
        Some(held) if asker.as_deref() != Some(held.device_id.as_str()) => {
            held.cols = cols;
            held.rows = rows;
        }
        _ => {
            pane.cols = cols;
            pane.rows = rows;
        }
    }
    Ok(json!({"cols":pane.cols,"rows":pane.rows}))
}

/// Gives a pane its own size back. False when nobody held it.
fn released(saved: &mut StoredPane) -> bool {
    let Some(held) = saved.pane.sized_by.take() else {
        return false;
    };
    // A size the pane never had is no size to go back to.
    if held.cols > 0 && held.rows > 0 {
        saved.pane.cols = held.cols;
        saved.pane.rows = held.rows;
    }
    true
}

/// The columns or rows `name` of a request: a size a pane can have.
fn cells(params: &Value, name: &str) -> Result<u32> {
    let value = errors::param_u64(params, name)?;
    u32::try_from(value)
        .ok()
        .filter(|value| (1..=limits::PANE_MAX_CELLS).contains(&(*value as usize)))
        .ok_or_else(|| errors::invalid("The size is outside the supported range"))
}

/// The size `pane.create` asks for, when it asks for one, is one a pane can have.
pub(crate) fn check_new(params: &Value) -> Result<()> {
    for name in ["cols", "rows"] {
        if params.get(name).is_some_and(|value| !value.is_null()) {
            cells(params, name)?;
        }
    }
    Ok(())
}

/// The paired device a connection belongs to; none for the computer's own client.
pub(crate) fn device_of(core: &Core, connection: &str) -> Option<String> {
    core.clients
        .get(connection)?
        .actor
        .as_ref()?
        .device_id
        .clone()
}

/// `pane.size.claim` and `pane.size.release`.
pub(crate) fn request(
    core: &mut Core,
    connection: &str,
    method: &str,
    params: &Value,
) -> Result<Value> {
    let id = errors::param_str(params, "paneId")?.to_owned();
    let mut saved = core
        .panes
        .get(&id)
        .filter(|running| !running.stored.closed)
        .ok_or_else(|| errors::not_found("Pane not found"))?
        .stored
        .clone();
    if saved.pane.mode != PaneMode::Terminal {
        return Err(errors::invalid("Only a terminal pane has a size to hold"));
    }
    let result = if method == method::PANE_SIZE_CLAIM {
        // A pane fenced by a move takes no new claim; taking one back always works.
        crate::moves::refuse_busy(&saved.pane)?;
        claim(core, connection, params, &mut saved)?
    } else {
        let held = released(&mut saved);
        let result = model::to_value(&PaneSizeReleaseResult {
            cols: saved.pane.cols,
            rows: saved.pane.rows,
        })?;
        if !held {
            return Ok(result);
        }
        result
    };
    let events = vec![model::pane_updated(&saved.pane)?];
    let mutation = core.mutate(connection, method, params, |tx| {
        persist_pane(tx, &saved)?;
        Ok((result, events))
    })?;
    if !mutation.repeated {
        errors::invariant(
            core.panes.get_mut(&id),
            "Pane disappeared after its size changed",
        )?
        .stored = saved.clone();
        core.apply_terminal_size(&id, &saved)?;
    }
    Ok(mutation.result)
}

fn claim(core: &Core, connection: &str, params: &Value, saved: &mut StoredPane) -> Result<Value> {
    let device = device_of(core, connection)
        .ok_or_else(|| errors::forbidden_role("Only a paired device sizes a pane to itself"))?;
    let (cols, rows) = (cells(params, "cols")?, cells(params, "rows")?);
    let held = match saved.pane.sized_by.take() {
        Some(held) if held.device_id != device => {
            return Err(errors::pane_busy(format!(
                "The pane is sized by {}",
                held.name
            )));
        }
        // The same device asking again keeps the size to go back to.
        Some(held) => held,
        None => PaneSizedBy {
            name: device_name(core, &device)?,
            device_id: device,
            since: core.timestamp(),
            cols: saved.pane.cols,
            rows: saved.pane.rows,
        },
    };
    saved.pane.cols = cols;
    saved.pane.rows = rows;
    saved.pane.sized_by = Some(held.clone());
    model::to_value(&PaneSizeClaimResult {
        cols,
        rows,
        sized_by: held,
    })
}

fn device_name(core: &Core, device: &str) -> Result<String> {
    let record: Option<Device> = StorePort::device(&core.store, device).map_err(errors::storage)?;
    let record = record.ok_or_else(|| errors::unauthorized("Unknown or revoked device"))?;
    Ok(record
        .name
        .chars()
        .take(limits::PANE_SIZED_BY_NAME_CHARS)
        .collect())
}

/// Gives a pane its size back on the engine's own account: the engine, not a client, decided to.
fn restore(core: &mut Core, id: &str, operation: &str) -> Result<()> {
    let Some(running) = core.panes.get(id).filter(|running| !running.stored.closed) else {
        return Ok(());
    };
    let mut saved = running.stored.clone();
    if !released(&mut saved) {
        return Ok(());
    }
    core.save_pane(id, saved.clone(), operation, vec![])?;
    core.apply_terminal_size(id, &saved)
}

/// The person acted on a pane from `connection` (input, focus): when another device holds its
/// size, the pane goes back to the computer's. A failure is logged and never stops the act.
pub(crate) fn computer_acted(core: &mut Core, connection: &str, id: &str) {
    let Some(holder) = core
        .panes
        .get(id)
        .and_then(|running| running.stored.pane.sized_by.as_ref())
        .map(|held| held.device_id.clone())
    else {
        return;
    };
    if device_of(core, connection).as_deref() == Some(holder.as_str()) {
        return;
    }
    errors::log_if_failed(
        "engine.pane_size_restore_failed",
        restore(core, id, "pane.size.restore"),
    );
}

/// A connection closed: when it was the last of a device, the panes that device sized go back.
pub(crate) fn device_left(core: &mut Core, gone: Option<&Connected>) {
    let Some(device) = gone
        .and_then(|client| client.actor.as_ref())
        .and_then(|actor| actor.device_id.clone())
    else {
        return;
    };
    let still_here = core.clients.values().any(|client| {
        !client.outbox.is_closed()
            && client
                .actor
                .as_ref()
                .and_then(|actor| actor.device_id.as_deref())
                == Some(device.as_str())
    });
    if still_here {
        return;
    }
    for id in sized_by(core, Some(&device)) {
        errors::log_if_failed(
            "engine.pane_size_restore_failed",
            restore(core, &id, "pane.size.disconnect"),
        );
    }
}

/// The engine started: no device is connected, so no pane stays sized by one.
pub(crate) fn settle_after_restart(core: &mut Core) {
    for id in sized_by(core, None) {
        errors::log_if_failed(
            "engine.pane_size_restore_failed",
            restore(core, &id, "pane.size.restart"),
        );
    }
}

/// The panes a device sized, or any device when none is named.
fn sized_by(core: &Core, device: Option<&str>) -> Vec<String> {
    core.panes
        .iter()
        .filter(|(_, running)| {
            !running.stored.closed
                && running
                    .stored
                    .pane
                    .sized_by
                    .as_ref()
                    .is_some_and(|held| device.is_none_or(|device| held.device_id == device))
        })
        .map(|(id, _)| id.clone())
        .collect()
}

#[cfg(test)]
mod tests;
