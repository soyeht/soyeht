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
use soyeht_platform::log;
use soyeht_protocol::{
    Device, DevicePairDecideParams, DevicePairDecideResult, DevicePairStartParams,
    DevicePairStartResult, DevicePairedDraft, DeviceRevokeParams, DeviceRevokeResult,
    DeviceRevokedDraft, Role, event, limits, method, pairing_link,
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
    let repeat = match core.clients.get(connection) {
        Some(client) => {
            StorePort::idempotency_receipt(&core.store, &client.scope, &start.idempotency_key)
                .map_err(errors::storage)?
                .is_some()
        }
        None => false,
    };
    // The person's confirmation of a tailnet change, which only the local human can make
    // (`authorize_device_management` has already seen to that). Pinned only when the window is
    // made now: a replayed call confirms nothing.
    let confirms = core.approval().asks_for_code() && start.confirm_tailnet == Some(true);
    if confirms && !repeat {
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
        let evicted = core.pairing.windows.bind(&code, connection);
        if confirms {
            pairing_gate::confirm_tailnet(core)?;
        }
        // The new window is good whatever happens here: a request that could not be denied
        // still ends with its window's ten minutes.
        let scope = format!("pair-evicted:{code}");
        if let Err(error) = deny_closed_windows(core, Some(connection), &scope, &evicted, now) {
            log::failure("engine.pairing_evicted_not_denied", &error);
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
    core.push.drop_device(id);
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

pub(super) const WINDOW_USED: &str = "Pairing code already used";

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
    let now = core.now_unix();
    let mut refused = Vec::new();
    let held = pending.clone();
    pending.approved = Some(approve);
    if approve {
        if !StorePort::pair_window_active(&core.store, &pending.code, now)
            .map_err(errors::storage)?
        {
            return Err(errors::unauthorized("Pairing code expired or already used"));
        }
        if asks_for_code {
            core.check_approval_code(&held, decide.approval_code.as_deref())?;
        }
        pending.token = Some(auth::token().map_err(|error| errors::internal(error.to_string()))?);
        pending.device = Some(approved_device(core, &pending, &public, asks_for_code)?);
        refused = other_window_requests(core, &pending.code, id, now)?;
    }
    let decided = model::to_value(&DevicePairDecideResult {
        request_id: decide.request_id.clone(),
        approved: approve,
    })?;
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
            for other in &refused {
                tx.update_pair_request(&other.id, other)?;
            }
            Ok((decided, events))
        })?
        .result;
    notify_pair_decision(core, &pending, &refused)?;
    Ok(result)
}

fn approved_device(
    core: &Core,
    pending: &Pending,
    public: &ed25519_dalek::VerifyingKey,
    asks_for_code: bool,
) -> Result<Device> {
    Ok(Device {
        device_id: Uuid::new_v4().to_string(),
        name: pending.shown_name(),
        fingerprint: auth::fingerprint(public),
        revoked: false,
        kind: pending.kind.clone(),
        // Where the person's code is asked for, a device is dated and named for where it
        // came from, so that adding one is not silent (ADR 0164). The Mac writes neither.
        added_at: asks_for_code
            .then(|| crate::device_notices::time_text(core.now_unix()))
            .transpose()?,
        node: asks_for_code.then(|| pending.node_name.clone()).flatten(),
    })
}

/// Every other undecided request on `code`, marked denied because the window has been consumed.
fn other_window_requests(
    core: &Core,
    code: &str,
    approved_id: &str,
    now: i64,
) -> Result<Vec<Pending>> {
    let active: Vec<Pending> =
        StorePort::active_pair_requests(&core.store, now).map_err(errors::storage)?;
    let mut refused = Vec::new();
    for mut other in active {
        if other.code == code && other.id != approved_id && other.approved.is_none() {
            other.approved = Some(false);
            refused.push(other);
        }
    }
    Ok(refused)
}

/// Marks undecided requests on closed windows denied, forgets their codes, and tells their
/// waiting devices (and owning window, when still connected).
pub(super) fn deny_closed_windows(
    core: &mut Core,
    owner: Option<&str>,
    scope: &str,
    closed: &[String],
    now: i64,
) -> Result<()> {
    if closed.is_empty() {
        return Ok(());
    }
    let active: Vec<Pending> =
        StorePort::active_pair_requests(&core.store, now).map_err(errors::storage)?;
    let mut denied = Vec::new();
    for mut request in active {
        if closed.iter().any(|window| window == &request.code) && request.approved.is_none() {
            request.approved = Some(false);
            denied.push(request);
        }
    }
    if denied.is_empty() {
        return Ok(());
    }
    StorePort::mutate(&mut core.store, scope, "denied", "denied", |tx| {
        for request in &denied {
            tx.update_pair_request(&request.id, request)?;
        }
        Ok((serde_json::json!({}), vec![]))
    })
    .map_err(errors::storage)?;
    for request in &denied {
        core.pairing.codes.forget(&request.id);
        if request.proved {
            core.send_pair_result_to_devices(request, None)?;
            if let Some(connection) = owner {
                core.send_pair_result(connection, request)?;
            }
        }
    }
    Ok(())
}

/// Tells the device of `decided` its answer, and those of `refused` that the code is used up; the
/// windows that show a denied or refused one are told too.
fn notify_pair_decision(core: &mut Core, decided: &Pending, refused: &[Pending]) -> Result<()> {
    let used = refused.iter().map(|other| (other, Some(WINDOW_USED)));
    for (request, reason) in std::iter::once((decided, None)).chain(used) {
        core.pairing.codes.forget(&request.id);
        core.send_pair_result_to_devices(request, reason)?;
        if request.approved == Some(false) && request.proved {
            if core.approval().asks_for_code() {
                if let Some(window) = core.pairing.windows.owner(&request.code) {
                    core.send_pair_result_with(window, request, reason)?;
                }
            } else {
                let payload = model::to_value(&core.pair_result_event(request, reason))?;
                core.transient_event(event::PAIR_RESULT, payload)?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{dispatch::Outcome, outbox};
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use ed25519_dalek::SigningKey;
    use serde_json::{Value, json};
    use soyeht_protocol::{device_auth, frame::Frame};

    fn fresh_key() -> String {
        Uuid::new_v4().to_string()
    }

    /// A device that asked to pair with the code of one window.
    struct Asking {
        connection: String,
        told: outbox::Receiver,
        request: String,
        proof: String,
    }

    impl Asking {
        fn begin(core: &mut Core, code: &str, name: &str) -> Self {
            let (outbox, told) = outbox::channel();
            let connection = core.connect(false, false, outbox).unwrap();
            let public = SigningKey::from_bytes(&seed(name)).verifying_key();
            let params = json!({"code": code, "deviceName": name, "idempotencyKey": fresh_key(),
                "devicePublicKey": STANDARD.encode(public.as_bytes())});
            let begun = core
                .pair_serve(&connection, method::PAIR_BEGIN, &params, None)
                .unwrap();
            let challenge = STANDARD
                .decode(begun["challenge"].as_str().unwrap())
                .unwrap();
            let challenge = challenge.try_into().unwrap();
            Self {
                connection,
                told,
                request: begun["requestId"].as_str().unwrap().to_owned(),
                proof: device_auth::pair_proof(code, public.as_bytes(), &challenge, name).unwrap(),
            }
        }

        fn prove(&self, core: &mut Core) -> Value {
            let params = json!({"requestId": self.request, "proof": self.proof,
                "idempotencyKey": fresh_key()});
            core.pair_serve(&self.connection, method::PAIR_PROVE, &params, None)
                .unwrap()
        }
    }

    fn seed(name: &str) -> [u8; 32] {
        [name.as_bytes()[0]; 32]
    }

    async fn drain(told: &mut outbox::Receiver) -> Vec<String> {
        let mut messages = Vec::new();
        let wait = std::time::Duration::from_millis(20);
        while let Ok(Ok(Some(message))) = tokio::time::timeout(wait, told.next()).await {
            if let Frame::Json(bytes) = message.frame {
                messages.push(String::from_utf8_lossy(&bytes).into_owned());
            }
        }
        messages
    }

    fn says_used(messages: &[String], request: &str) -> bool {
        messages.iter().any(|message| {
            [event::PAIR_RESULT, request, WINDOW_USED]
                .iter()
                .all(|part| message.contains(part))
        })
    }

    fn waiting(core: &Core, window: &str) -> usize {
        let view = core.pending_pair_view(window).unwrap();
        view.as_array().unwrap().len()
    }

    #[tokio::test]
    async fn approving_one_request_refuses_the_others_of_its_window_now_and_when_they_prove() {
        let directory = std::env::temp_dir().join(format!("soyeht-pair-two-{}", fresh_key()));
        std::fs::create_dir(&directory).unwrap();
        let mut core = Core::open(&directory).unwrap();
        let (outbox, mut window_told) = outbox::channel();
        let window = core.connect(true, true, outbox).unwrap();
        let hello = json!({"jsonrpc":"2.0","id":1,"method":"hello","params":{
            "client":"pair-test","clientVersion":"1","protocolVersion":1}});
        assert!(matches!(
            core.dispatch(&window, hello),
            Ok(Outcome::Reply(_))
        ));
        core.clients.get_mut(&window).unwrap().events = true;
        let start = json!({"idempotencyKey": fresh_key()});
        let started = core
            .device_request(&window, method::DEVICE_PAIR_START, &start)
            .unwrap();
        let code = started["code"].as_str().unwrap();

        let allowed = Asking::begin(&mut core, code, "allowed");
        let mut proved = Asking::begin(&mut core, code, "proved");
        let mut late = Asking::begin(&mut core, code, "late");
        let digits = allowed.prove(&mut core)["approvalCode"].clone();
        proved.prove(&mut core);
        assert_eq!(waiting(&core, &window), 2);

        let mut decide = json!({"requestId": allowed.request, "approve": true,
            "idempotencyKey": fresh_key()});
        if digits.is_string() {
            decide["approvalCode"] = digits;
        }
        core.device_request(&window, method::DEVICE_PAIR_DECIDE, &decide)
            .unwrap();
        assert_eq!(waiting(&core, &window), 0);
        assert!(says_used(&drain(&mut proved.told).await, &proved.request));
        assert!(says_used(&drain(&mut window_told).await, &proved.request));

        // One that proves itself only now is told the same, and no window is asked about it.
        drain(&mut late.told).await;
        assert!(late.prove(&mut core)["approvalCode"].is_null());
        assert!(says_used(&drain(&mut late.told).await, &late.request));
        assert!(drain(&mut window_told).await.is_empty());
        assert_eq!(waiting(&core, &window), 0);
        crate::test_paths::remove_after(core, directory);
    }
}
