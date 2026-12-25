//! Device management: who may open a pairing window, decide a request or revoke a device
//! (ADR 0128, 0162, 0163, 0164), and the methods that do it.

use super::{Pending, refusal};
use crate::{
    auth,
    core::Core,
    errors::{self, Result},
    model, pairing_gate,
    ports::StorePort,
};
use chrono::SecondsFormat;
use serde_json::Value;
use soyeht_protocol::{
    Device, DevicePairDecideParams, DevicePairDecideResult, DevicePairStartParams,
    DevicePairStartResult, DevicePairedDraft, DeviceRevokeParams, DeviceRevokeResult,
    DeviceRevokedDraft, Role, limits, method, pairing_link,
};
use uuid::Uuid;

/// The check `dispatch` makes before it looks for a stored result: the answer to the app's call
/// is kept under a replay scope that has no signed-app bit, so a shell that repeated the app's
/// client name, parameters and key would be handed it (ADR 0163).
pub(super) fn authorize_before_replay(
    core: &Core,
    connection: &str,
    method: &str,
    params: &Value,
) -> Result<()> {
    match method {
        method::DEVICE_PAIR_START | method::DEVICE_PAIR_DECIDE | method::DEVICE_REVOKE => {
            authorize_device_management(core, connection, method, params)
        }
        _ => Ok(()),
    }
}

/// Who may change which devices can control this computer (ADR 0128, 0162, 0163, 0164). Opening a
/// pairing window, deciding a request and revoking a device are the signed app's alone where the
/// engine attests the app (macOS): a window lets a device put its own name in front of the
/// person. Where it cannot (`Approval::Refused`), no connection is the app and all three are
/// refused. Where the person's code stands in for the app (`Approval::PersonsCode`), the local
/// human may call them, and deciding is the local connection that opened the request's
/// window. A paired device may only revoke itself. `authorize_before_replay` asks before a
/// stored result is looked up, and `device_request` asks again.
fn authorize_device_management(
    core: &Core,
    connection: &str,
    method: &str,
    params: &Value,
) -> Result<()> {
    let client = core.clients.get(connection);
    let actor = client.and_then(|client| client.actor.as_ref());
    let own_revocation = method == method::DEVICE_REVOKE && {
        let target: DeviceRevokeParams = model::typed_params(params)?;
        actor.is_some_and(|actor| actor.device_id.as_deref() == Some(target.device_id.as_str()))
    };
    let approval = core.approval();
    let app = client.is_some_and(|client| approval.admits_local_human(client.signed_ui));
    let allowed = match actor.map(|actor| &actor.role) {
        Some(Role::HumanLocal) => app,
        Some(Role::HumanDevice) => own_revocation,
        _ => false,
    };
    if allowed {
        if approval.asks_for_code() && method == method::DEVICE_PAIR_DECIDE {
            require_own_window(core, connection, params)?;
        }
        return Ok(());
    }
    Err(refusal(
        matches!(actor.map(|actor| &actor.role), Some(Role::HumanLocal)),
        approval,
    ))
}

/// A request is decided only by the connection that opened its window (ADR 0164). A request
/// that is gone is not this check's to answer: the call finds that out itself, or replays its
/// stored result.
fn require_own_window(core: &Core, connection: &str, params: &Value) -> Result<()> {
    let decide: DevicePairDecideParams = model::typed_params(params)?;
    let pending: Option<Pending> =
        StorePort::active_pair_request(&core.store, &decide.request_id, core.now_unix())
            .map_err(errors::storage)?;
    if pending.is_none_or(|pending| core.owns_window_of(connection, &pending)) {
        return Ok(());
    }
    Err(errors::forbidden_role(
        "A pairing request is decided in the window that opened it",
    ))
}

pub(super) fn device_request(
    core: &mut Core,
    connection: &str,
    method: &str,
    params: &Value,
) -> Result<Value> {
    // What a viewer is told of devices is not a change of who may control this computer.
    if crate::device_notices::handles(method) {
        return crate::device_notices::request(core, connection, method, params);
    }
    authorize_device_management(core, connection, method, params)?;
    match method {
        method::DEVICE_PAIR_START => device_pair_start(core, connection, method, params),
        method::DEVICE_REVOKE => device_revoke(core, connection, method, params),
        method::DEVICE_PAIR_DECIDE => device_pair_decide(core, connection, method, params),
        _ => Err(errors::internal("Method is not a device management method")),
    }
}

fn device_pair_start(
    core: &mut Core,
    connection: &str,
    method: &str,
    params: &Value,
) -> Result<Value> {
    let start: DevicePairStartParams = model::typed_params(params)?;
    // The person's confirmation of a tailnet change, which only the local human can make
    // (`authorize_device_management` has already seen to that). Pinned only when the window is
    // made now: a replayed call confirms nothing.
    let confirms = core.approval().asks_for_code() && start.confirm_tailnet == Some(true);
    if confirms {
        // Before a window is made: a confirmation of what is no longer there opens none.
        pairing_gate::check_confirmation(core, start.confirm_tailnet_pin.as_deref())?;
    }
    let random = auth::random_bytes().map_err(|error| errors::internal(error.to_string()))?;
    let code = pairing_link::window_code(&random);
    let now = core.now_unix();
    let expires = now + limits::PAIRING_WINDOW_SECONDS as i64;
    let expires_at = chrono::DateTime::from_timestamp(expires, 0)
        .ok_or_else(|| errors::internal("Pairing expiration is out of range"))?;
    let key = auth::engine_key_text(&core.engine_key);
    let uri = pairing_link::uri(core.store.store_id(), &core.pairing.address, &code, &key);
    let qr = pairing_link::qr(core.store.store_id(), &core.pairing.address, &code, &key);
    let started = model::to_value(&DevicePairStartResult {
        code: code.clone(),
        expires_at: expires_at.to_rfc3339_opts(SecondsFormat::Secs, true),
        uri,
        qr: Some(qr),
        reachability: None,
        tailnet_changed: None,
        tailnet_name: None,
        tailnet_pin: None,
    })?;
    let result = core
        .mutate(connection, method, params, |tx| {
            tx.open_pair_window(&code, expires, now)?;
            Ok((started, vec![]))
        })?
        .result;
    // Live state, not part of the idempotent record: a replay sees today's reachability.
    let mut result: DevicePairStartResult = serde_json::from_value(result)
        .map_err(|_| errors::internal("Stored pairing result is malformed"))?;
    // Only a window made now is this connection's; a replayed one stays with its opener.
    if core.approval().asks_for_code() && result.code == code {
        core.pairing.windows.bind(&code, connection);
        if confirms {
            pairing_gate::confirm_tailnet(core)?;
        }
    }
    result.reachability = Some(core.host.reachability().clone());
    let change = pairing_gate::tailnet_change(core);
    result.tailnet_changed = change.is_some().then_some(true);
    (result.tailnet_name, result.tailnet_pin) = match change {
        Some((name, pin)) => (name, Some(pin)),
        None => (None, None),
    };
    let result = model::to_value(&result)?;
    Ok(result)
}

fn device_revoke(core: &mut Core, connection: &str, method: &str, params: &Value) -> Result<Value> {
    let revoke: DeviceRevokeParams = model::typed_params(params)?;
    let id = revoke.device_id.as_str();
    let now = core.now_unix();
    let mut device: Device = StorePort::device(&core.store, id)
        .map_err(errors::storage)?
        .ok_or_else(|| errors::not_found("Device not found"))?;
    // Asked again (to close its panes, for instance), a revocation is answered and changes nothing:
    // the day its node stays refused runs from the first, and nobody is told twice.
    let again = std::mem::replace(&mut device.revoked, true);
    let revoked = model::to_value(&DeviceRevokeResult {
        device_id: revoke.device_id.clone(),
    })?;
    let event = model::pending(&DeviceRevokedDraft {
        device_id: revoke.device_id.clone(),
    })?;
    let result = core
        .mutate(connection, method, params, |tx| {
            if again {
                return Ok((revoked, vec![]));
            }
            tx.revoke_device(id, &device)?;
            // The node of a revoked device stays refused for a day (ADR 0164).
            soyeht_store::pairing_nodes::mark_revoked(tx, id, now)?;
            Ok((revoked, vec![event]))
        })?
        .result;
    for (key, client) in core
        .clients
        .iter()
        .filter(|(_, c)| c.actor.as_ref().and_then(|a| a.device_id.as_deref()) == Some(id))
    {
        // A device that revokes itself reads the answer first: its connection closes after it.
        if key == connection {
            client.outbox.close_after_answer(
                crate::outbox::CloseReason::DeviceRevoked,
                method::DEVICE_REVOKE,
            );
        } else {
            client
                .outbox
                .close(crate::outbox::CloseReason::DeviceRevoked);
        }
    }
    Ok(result)
}

fn device_pair_decide(
    core: &mut Core,
    connection: &str,
    method: &str,
    params: &Value,
) -> Result<Value> {
    let decide: DevicePairDecideParams = model::typed_params(params)?;
    let id = decide.request_id.as_str();
    let mut pending = core.pending_pair(id)?;
    if !pending.proved || pending.approved.is_some() {
        return Err(errors::transition_refused(
            "Pairing request is not awaiting consent",
        ));
    }
    let public =
        auth::public_key(&pending.key).map_err(|error| errors::invalid(error.to_string()))?;
    let approve = decide.approve;
    let asks_for_code = core.approval().asks_for_code();
    if asks_for_code && !core.owns_window_of(connection, &pending) {
        return Err(errors::forbidden_role(
            "A pairing request is decided in the window that opened it",
        ));
    }
    let held = pending.clone();
    pending.approved = Some(approve);
    if approve {
        let available = StorePort::pair_window_active(&core.store, &pending.code, core.now_unix())
            .map_err(errors::storage)?;
        if !available {
            return Err(errors::unauthorized("Pairing code expired or already used"));
        }
        if asks_for_code {
            core.check_approval_code(&held, decide.approval_code.as_deref())?;
        }
        pending.token = Some(auth::token().map_err(|error| errors::internal(error.to_string()))?);
        pending.device = Some(Device {
            device_id: Uuid::new_v4().to_string(),
            name: pending.shown_name(),
            fingerprint: auth::fingerprint(&public),
            revoked: false,
            kind: pending.kind.clone(),
            // Where the person's code is asked for, a device is dated and named for where it
            // came from, so that adding one is not silent (ADR 0164). The Mac writes neither.
            added_at: asks_for_code
                .then(|| crate::device_notices::time_text(core.now_unix()))
                .transpose()?,
            node: asks_for_code.then(|| pending.node_name.clone()).flatten(),
        });
    }
    let decided = model::to_value(&DevicePairDecideResult {
        request_id: decide.request_id.clone(),
        approved: approve,
    })?;
    let now = core.now_unix();
    let paired = pending
        .device
        .as_ref()
        .map(|device| {
            model::pending(&DevicePairedDraft {
                device: device.clone(),
            })
        })
        .transpose()?;
    let result = core
        .mutate(connection, method, params, |tx| {
            let mut events = vec![];
            if let Some(device) = &pending.device {
                let token = pending
                    .token
                    .as_deref()
                    .ok_or(soyeht_store::database::Error::ApprovedPairTokenMissing)?;
                tx.consume_pair_window_and_insert_device(
                    &pending.code,
                    &device.device_id,
                    device,
                    public.as_bytes(),
                    &auth::token_hash(token),
                )?;
                // The device's node is known from its `pair.begin`: it is the device's from
                // now on, so a phone that has not reconnected yet cannot pair another (ADR 0164).
                if let Some(node) = &pending.node {
                    soyeht_store::pairing_nodes::record_in(tx, &device.device_id, node, now)?;
                }
                events.extend(paired);
            }
            tx.update_pair_request(id, &pending)?;
            Ok((decided, events))
        })?
        .result;
    core.pairing.codes.forget(id);
    for (connection, _) in core
        .clients
        .iter()
        .filter(|(_, c)| c.pair_request.as_deref() == Some(id))
    {
        core.send_pair_result(connection, &pending)?;
    }
    Ok(result)
}
