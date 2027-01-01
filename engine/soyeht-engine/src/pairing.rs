use crate::{
    auth,
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
    model,
    network::TailnetUpdate,
    pairing_approval::{Approval, Verdict, device_name, known_kind},
    pairing_gate,
    pairing_peers::{Admitted, Refusal},
    ports::{Clock, StorePort},
    ui_attestation,
};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use soyeht_platform::log;
use soyeht_protocol::{
    Device, DeviceKind, DevicePairPending, DevicePairRequestedDraft, PairBeginParams,
    PairBeginResult, PairProveParams, PairProveResult, PairResultEvent, event, limits, method,
};
use std::sync::Once;
use uuid::Uuid;

/// A pairing request as the store keeps it. It holds no approval code: that lives in memory only
/// (`pairing_approval`).
#[derive(Serialize, Deserialize, Clone, Debug)]
pub(crate) struct Pending {
    pub(crate) id: String,
    /// The code of the window the request came in on, not the person's approval code.
    pub(crate) code: String,
    /// What the device sent as its name, which its proof is made over; it is shown as
    /// [`Pending::shown_name`].
    name: String,
    key: String,
    challenge: [u8; 32],
    proved: bool,
    pub(crate) approved: Option<bool>,
    token: Option<String>,
    device: Option<Device>,
    pub(crate) expires: i64,
    /// The tailnet node `pair.begin` came from, where the person's code is asked for: `pair.prove`
    /// must come from the same one (ADR 0164).
    #[serde(default)]
    node: Option<String>,
    /// That node's name, shown in the notice of a device added.
    #[serde(default)]
    node_name: Option<String>,
    /// What the device said it is in `pair.begin` (contract 22, section 5); a request kept by an
    /// engine from before the field has none.
    #[serde(default)]
    kind: Option<DeviceKind>,
}

impl Pending {
    /// The name the person is shown for the device: its own word, cleaned, never refused.
    pub(crate) fn shown_name(&self) -> String {
        device_name(&self.name)
    }
}

/// The calls `device_request` serves: who may control this computer, and what a person is told of
/// devices being added to it.
pub(crate) fn handles_device_method(method: &str) -> bool {
    matches!(
        method,
        method::DEVICE_PAIR_START | method::DEVICE_PAIR_DECIDE | method::DEVICE_REVOKE
    ) || crate::device_notices::handles(method)
}

fn active_pending<S: StorePort, C: Clock + ?Sized>(
    store: &S,
    clock: &C,
    id: &str,
) -> Result<Pending> {
    store
        .active_pair_request(id, clock.now_unix())
        .map_err(errors::storage)?
        .ok_or_else(|| errors::unauthorized("Pairing request missing or expired"))
}

/// Says, once for the process, that this engine does not carry our signature and so cannot tell
/// the signed app from another program: the one line the log has for it, whichever refusal found
/// it out first (a pairing or the trust of a folder). Its kind only, never a message.
pub(crate) fn log_engine_not_signed() {
    static LOGGED: Once = Once::new();
    LOGGED.call_once(|| {
        log::event(
            "engine.attestation_unavailable",
            &[("reason", "engine_not_signed")],
        );
    });
}

/// The refusal of a window, a decision or a revocation. When a local human is refused because this engine
/// does not carry our signature, it cannot tell the signed app from any other program, so even the
/// app is refused: say so, and log it once with its kind only (docs/dev-local.md says how to sign
/// the engine). On a system that attests nothing the app cannot be told from a shell either, and
/// the refusal says that the app cannot yet prove itself there (ADR 0162).
fn refusal(local_human: bool, approval: Approval) -> errors::Error {
    // No signature to blame and nothing to log: this is the system's rule, not an engine fault.
    if local_human && (approval == Approval::Refused || !ui_attestation::available()) {
        return errors::forbidden_role(
            "Pairing is started and approved, and other devices are revoked, only in the signed Soyeht app, and on this system the app cannot yet prove itself to the engine, so no pairing is started or approved and no device is revoked here",
        );
    }
    if local_human && ui_attestation::engine_cannot_attest() {
        log_engine_not_signed();
        return errors::forbidden_role(
            "This engine does not carry the Soyeht signature, so it cannot tell the Soyeht app from other programs and starts no pairing, approves none and revokes no device; install the signed engine (docs/dev-local.md)",
        );
    }
    errors::forbidden_role(
        "Pairing is started and approved, and other devices are revoked, in the Soyeht app on this computer",
    )
}

/// The window among `windows` that a `pair.begin` names, by `codeId` or, from a device that was
/// not told of it, by the code. Each window comes with what the caller wants back of it. Every one
/// is compared, each in constant time.
pub(crate) fn named_window<'a, T>(
    code: Option<&str>,
    code_id: Option<&str>,
    windows: impl Iterator<Item = (&'a str, T)>,
) -> Result<(String, T)> {
    let (given, named_by): (&str, fn(&str) -> String) = match (code, code_id) {
        (Some(code), None) => (code, str::to_owned),
        (None, Some(id)) => (id, auth::pair_code_id),
        _ => {
            return Err(errors::invalid(
                "pair.begin names its window by exactly one of code and codeId",
            ));
        }
    };
    windows
        .fold(None, |found, (window, of)| {
            let named = auth::same_token(&named_by(window), given);
            if named { Some((window, of)) } else { found }
        })
        .map(|(window, of)| (window.to_owned(), of))
        .ok_or_else(|| errors::unauthorized("Pairing code expired or invalid"))
}

/// What a device reads when its request was denied where the person is.
fn denial_text(approval: Approval) -> &'static str {
    if approval.asks_for_code() {
        "Denied on the computer"
    } else {
        "Denied on Mac"
    }
}

impl Core {
    fn pairing_client(&self, connection: &str) -> Result<&model::Connected> {
        errors::invariant(
            self.clients.get(connection),
            "Pairing connection disappeared",
        )
    }

    fn pairing_client_mut(&mut self, connection: &str) -> Result<&mut model::Connected> {
        errors::invariant(
            self.clients.get_mut(connection),
            "Pairing connection disappeared",
        )
    }

    /// The requests awaiting the person, as `connection` sees them: where the person's code is asked
    /// for, only the ones that came in on a window this connection opened.
    pub fn pending_pair_view(&self, connection: &str) -> Result<Value> {
        let rows: Vec<Pending> = StorePort::active_pair_requests(&self.store, self.now_unix())
            .map_err(errors::storage)?;
        let own_windows_only = self.approval().asks_for_code();
        let mut requests = vec![];
        for pending in rows {
            if pending.proved
                && pending.approved.is_none()
                && (!own_windows_only || self.owns_window_of(connection, &pending))
            {
                let public = auth::public_key(&pending.key)
                    .map_err(|error| errors::internal(error.to_string()))?;
                let expires_at = chrono::DateTime::from_timestamp(pending.expires, 0)
                    .ok_or_else(|| errors::internal("Pairing expiration is out of range"))?
                    .to_rfc3339();
                requests.push(DevicePairPending {
                    kind: "device_pair".into(),
                    device_name: pending.shown_name(),
                    request_id: pending.id,
                    fingerprint: auth::fingerprint(&public),
                    device_kind: pending.kind,
                    expires_at,
                });
            }
        }
        model::to_value(&requests)
    }

    /// The check `dispatch` makes before it looks for a stored result (ADR 0163).
    pub(crate) fn authorize_before_replay(
        &self,
        connection: &str,
        method: &str,
        params: &Value,
    ) -> Result<()> {
        devices::authorize_before_replay(self, connection, method, params)
    }

    pub fn device_request(
        &mut self,
        connection: &str,
        method: &str,
        params: &Value,
    ) -> Result<Value> {
        devices::device_request(self, connection, method, params)
    }

    pub(crate) fn deny_closed_windows(&mut self, scope: &str, closed: &[String]) -> Result<()> {
        let now = self.now_unix();
        devices::deny_closed_windows(self, None, scope, closed, now)
    }

    pub(crate) fn pending_pair(&self, id: &str) -> Result<Pending> {
        active_pending(&self.store, self.clock.as_ref(), id)
    }

    pub fn pair_request(
        &mut self,
        connection: &str,
        method: &str,
        params: &Value,
    ) -> Result<Outcome> {
        if self.pairing_client(connection)?.actor.is_some() {
            return Err(errors::unauthorized("Pairing requires a fresh connection"));
        }
        // Before any stored answer is looked up: a replay from where no device pairs gets none.
        if self.approval().asks_for_code() {
            return pairing_gate::pair_offload(self, connection, method, params);
        }
        self.pair_serve(connection, method, params, None)
            .map(Outcome::Reply)
    }

    /// Serves `pair.begin` or `pair.prove` for a peer the rules admitted (`admitted` is `None`
    /// where the person's code is not asked for, and no peer rule applies).
    pub(crate) fn pair_serve(
        &mut self,
        connection: &str,
        method: &str,
        params: &Value,
        admitted: Option<Admitted>,
    ) -> Result<Value> {
        if self.pairing_client(connection)?.actor.is_some() {
            return Err(errors::unauthorized("Pairing requires a fresh connection"));
        }
        let fingerprint = auth::call_fingerprint(method, params);
        if method == method::PAIR_BEGIN {
            let begin: PairBeginParams = model::typed_params(params)?;
            return self.pair_begin(connection, &fingerprint, begin, admitted.as_ref());
        }
        let prove: PairProveParams = model::typed_params(params)?;
        self.pair_prove(connection, &fingerprint, prove, admitted.as_ref())
    }

    fn pair_begin(
        &mut self,
        connection: &str,
        fingerprint: &str,
        begin: PairBeginParams,
        admitted: Option<&Admitted>,
    ) -> Result<Value> {
        let PairBeginParams {
            code,
            code_id,
            device_name: name,
            device_public_key: key,
            idempotency_key: idem,
            device_kind: kind,
        } = begin;
        // The size the contract allows, which every client keeps to: a longer name is parsed again
        // each time the requests are listed, under the Core lock.
        if name.len() > limits::DEVICE_NAME_BYTES {
            return Err(errors::invalid(
                "The device name is longer than the contract allows",
            ));
        }
        let public = auth::public_key(&key).map_err(|error| errors::invalid(error.to_string()))?;
        let scope = format!("pair:{}", auth::fingerprint(&public));
        let receipt =
            StorePort::idempotency_receipt(&self.store, &scope, &idem).map_err(errors::storage)?;
        if let Some(receipt) = receipt {
            if receipt.fingerprint != fingerprint {
                return Err(errors::idempotency_conflict(
                    "Pairing key reused with different content",
                ));
            }
            let result = receipt.result;
            let id = result["requestId"]
                .as_str()
                .ok_or_else(|| errors::internal("Missing pairing request"))?;
            let pending = self.pending_pair(id)?;
            self.require_begin_node(&pending, admitted)?;
            if let Some(admitted) = admitted {
                let own_device = pending.device.as_ref().map(|d| d.device_id.as_str());
                pairing_gate::check_node_table(self, &admitted.node, own_device)?;
            }
            self.require_pair_window(&pending)?;
            self.pairing_client_mut(connection)?.pair_request = Some(id.into());
            return Ok(result);
        }
        if let Some(admitted) = admitted {
            pairing_gate::check_node_table(self, &admitted.node, None)?;
        }
        let open = StorePort::active_pair_windows(&self.store, self.now_unix())
            .map_err(errors::storage)?;
        let (code, expires) = named_window(
            code.as_deref(),
            code_id.as_deref(),
            open.iter()
                .map(|(window, expires)| (window.as_str(), *expires)),
        )?;
        if self.approval().asks_for_code() {
            // A window nobody holds (its connection ended, or the engine restarted) has no one
            // to decide for it.
            if !self.pairing.windows.is_bound(&code) {
                return Err(errors::unauthorized("Pairing code expired or invalid"));
            }
        }
        let pending = Pending {
            id: Uuid::new_v4().to_string(),
            code,
            name,
            key,
            challenge: auth::random_bytes().map_err(|error| errors::internal(error.to_string()))?,
            proved: false,
            approved: None,
            token: None,
            device: None,
            expires,
            node: admitted.map(|admitted| admitted.node.id.clone()),
            node_name: admitted.and_then(|admitted| admitted.node.name.clone()),
            kind: known_kind(kind.as_deref()),
        };
        let now = self.now_unix();
        // Signed here and kept in the receipt: a replay answers with the same proof.
        let engine_proof = auth::sign(
            &self.engine_key,
            &auth::engine_pair_bytes(&pending.id, &pending.challenge, public.as_bytes()),
        );
        let result = model::to_value(&PairBeginResult {
            request_id: pending.id.clone(),
            challenge: STANDARD.encode(pending.challenge),
            engine_proof: Some(engine_proof),
        })?;
        let mutation = StorePort::mutate(&mut self.store, &scope, &idem, fingerprint, |tx| {
            tx.insert_pair_request(&pending.id, &pending, expires, now)?;
            Ok((result, vec![]))
        })
        .map_err(errors::storage)?;
        self.pairing_client_mut(connection)?.pair_request =
            mutation.result["requestId"].as_str().map(str::to_owned);
        Ok(mutation.result)
    }

    fn pair_prove(
        &mut self,
        connection: &str,
        fingerprint: &str,
        prove: PairProveParams,
        admitted: Option<&Admitted>,
    ) -> Result<Value> {
        let PairProveParams {
            request_id: id,
            proof,
            idempotency_key: idem,
        } = prove;
        if self.pairing_client(connection)?.pair_request.as_deref() != Some(id.as_str()) {
            return Err(errors::unauthorized(
                "Begin pairing on this connection first",
            ));
        }
        let mut pending = self.pending_pair(&id)?;
        self.require_begin_node(&pending, admitted)?;
        self.require_pair_window(&pending)?;
        let public = auth::public_key(&pending.key)
            .map_err(|error| errors::unauthorized(error.to_string()))?;
        if !auth::pair_proof(
            &pending.code,
            &public,
            &pending.challenge,
            &pending.name,
            &proof,
        ) {
            return Err(errors::unauthorized("Invalid pairing proof"));
        }
        let scope = format!("pair:{}", auth::fingerprint(&public));
        let was_proved = pending.proved;
        pending.proved = true;
        let events = if was_proved || pending.approved.is_some() {
            vec![]
        } else {
            vec![model::pending(&DevicePairRequestedDraft {
                request_id: id.clone(),
                device_name: pending.shown_name(),
                fingerprint: auth::fingerprint(&public),
                device_kind: pending.kind.clone(),
            })?]
        };
        let result = model::to_value(&PairProveResult {
            status: "pending".into(),
            approval_code: None,
        })?;
        let mutation = StorePort::mutate(&mut self.store, &scope, &idem, fingerprint, |tx| {
            tx.update_pair_request(&id, &pending)?;
            Ok((result, events))
        })
        .map_err(errors::storage)?;
        self.publish(&mutation.events)?;
        if pending.approved.is_some() {
            let reason = (pending.approved == Some(false)
                && !StorePort::pair_window_active(&self.store, &pending.code, self.now_unix())
                    .map_err(errors::storage)?)
            .then_some(devices::WINDOW_USED);
            self.send_pair_result_with(connection, &pending, reason)?;
        }
        // Added after the stored result is made, as `device.pair.start` adds `reachability`: a
        // replay is given the code from memory and the store never holds it.
        let Some(approval_code) = self.approval_code_for(&pending)? else {
            return Ok(mutation.result);
        };
        let mut proved: PairProveResult = serde_json::from_value(mutation.result)
            .map_err(|_| errors::internal("Stored pairing result is malformed"))?;
        proved.approval_code = Some(approval_code);
        model::to_value(&proved)
    }

    /// Records what a tailnet lookup changed and tells live clients when reachability moved or
    /// the remote pairing address changed. Without a tailnet listener, pairing links fall back to
    /// the loopback address.
    pub fn apply_tailnet(&mut self, update: TailnetUpdate, loopback: &str) -> Result<()> {
        let address = update
            .pair_address
            .map_or_else(|| loopback.to_string(), |address| address.to_string());
        let address_changed = self.pairing.address != address;
        self.pairing.address = address;
        let reach_changed = self.host.reach(update.reachability);
        if !reach_changed && !(address_changed && self.host.reachability().remote) {
            return Ok(());
        }
        self.transient_event(
            event::ENGINE_REACHABILITY_CHANGED,
            model::to_value(self.host.reachability())?,
        )
    }

    pub(crate) fn pair_result_event(
        &self,
        pending: &Pending,
        reason: Option<&str>,
    ) -> PairResultEvent {
        let approved = pending.approved == Some(true);
        PairResultEvent {
            request_id: pending.id.clone(),
            approved,
            device_token: approved.then(|| pending.token.clone()).flatten(),
            device_id: approved
                .then(|| pending.device.as_ref().map(|d| d.device_id.clone()))
                .flatten(),
            reason: (!approved).then(|| {
                reason
                    .unwrap_or_else(|| denial_text(self.approval()))
                    .into()
            }),
        }
    }

    pub(crate) fn send_pair_result(&self, connection: &str, pending: &Pending) -> Result<()> {
        self.send_pair_result_with(connection, pending, None)
    }

    pub(crate) fn send_pair_result_with(
        &self,
        connection: &str,
        pending: &Pending,
        reason: Option<&str>,
    ) -> Result<()> {
        let result = self.pair_result_event(pending, reason);
        if let Some(client) = self.clients.get(connection) {
            client.outbox.send(model::notification(
                event::PAIR_RESULT,
                model::to_value(&result)?,
            )?);
        }
        Ok(())
    }

    pub(crate) fn send_pair_result_to_devices(
        &self,
        pending: &Pending,
        reason: Option<&str>,
    ) -> Result<()> {
        for (connection, _) in self
            .clients
            .iter()
            .filter(|(_, client)| client.pair_request.as_deref() == Some(pending.id.as_str()))
        {
            self.send_pair_result_with(connection, pending, reason)?;
        }
        Ok(())
    }

    /// The third wrong code denies the request, as the person's own Deny would: it leaves the
    /// pending list of every window, and the device is told with `pair.result`. The window that
    /// opened the request is told the same way, since the call that made the third wrong code
    /// is answered with a refusal, not with the denial a Deny gets as its result.
    pub(crate) fn deny_after_wrong_codes(&mut self, pending: &Pending) -> Result<()> {
        let mut denied = pending.clone();
        denied.approved = Some(false);
        let scope = format!("pair-wrong-codes:{}", pending.id);
        StorePort::mutate(&mut self.store, &scope, "denied", "denied", |tx| {
            tx.update_pair_request(&denied.id, &denied)?;
            Ok((json!({}), vec![]))
        })
        .map_err(errors::storage)?;
        self.send_pair_result_to_devices(&denied, None)?;
        if let Some(window) = self.pairing.windows.owner(&denied.code) {
            self.send_pair_result(window, &denied)?;
        }
        Ok(())
    }

    /// The rule in force: a test's choice, else the system's.
    pub(crate) fn approval(&self) -> Approval {
        self.hooks
            .pairing_approval()
            .unwrap_or_else(Approval::for_this_system)
    }

    /// A request is begun and proved from one node (ADR 0164): where the person's code is asked for,
    /// the call must come from the node that began `pending`.
    fn require_begin_node(&mut self, pending: &Pending, admitted: Option<&Admitted>) -> Result<()> {
        let Some(admitted) = admitted else {
            return Ok(());
        };
        if pending.node.as_deref() == Some(admitted.node.id.as_str()) {
            return Ok(());
        }
        Err(pairing_gate::refused(self, Refusal::NodeChanged))
    }

    /// The code `pair.prove` answers a device with, when this engine asks for one and the request
    /// still awaits a decision.
    pub(crate) fn approval_code_for(&mut self, pending: &Pending) -> Result<Option<String>> {
        if !self.approval().asks_for_code() || pending.approved.is_some() {
            return Ok(None);
        }
        let now = self.now_unix();
        self.pairing
            .codes
            .issue(&pending.id, pending.expires, now)
            .map(Some)
    }

    /// Whether `connection` is the one whose window `pending` came in on.
    pub(crate) fn owns_window_of(&self, connection: &str, pending: &Pending) -> bool {
        self.pairing.windows.is_bound_to(&pending.code, connection)
    }

    /// An approved request is answered while its device is there and not revoked, whether or not
    /// its window still is. In the person's-code mode any other needs a held window.
    pub(crate) fn require_pair_window(&self, pending: &Pending) -> Result<()> {
        let answers = if pending.approved == Some(true) {
            let id = pending.device.as_ref().map(|device| &device.device_id);
            let stored: Option<Device> = id
                .map(|id| StorePort::device(&self.store, id))
                .transpose()
                .map_err(errors::storage)?
                .flatten();
            stored.is_some_and(|device| !device.revoked)
        } else {
            !self.approval().asks_for_code() || self.pairing.windows.is_bound(&pending.code)
        };
        if answers {
            return Ok(());
        }
        Err(errors::unauthorized("Pairing code expired or invalid"))
    }

    /// The active request a `pair.begin` is replaying with its own key and identical content.
    pub(crate) fn begin_replay_pending(
        &self,
        method: &str,
        params: &Value,
        begin: &PairBeginParams,
    ) -> Result<Option<Pending>> {
        // ignored: an invalid device key cannot match any stored receipt.
        let Ok(public) = auth::public_key(&begin.device_public_key) else {
            return Ok(None);
        };
        let scope = format!("pair:{}", auth::fingerprint(&public));
        let Some(receipt) =
            StorePort::idempotency_receipt(&self.store, &scope, &begin.idempotency_key)
                .map_err(errors::storage)?
        else {
            return Ok(None);
        };
        if receipt.fingerprint != auth::call_fingerprint(method, params) {
            return Ok(None);
        }
        let Some(id) = receipt.result["requestId"].as_str() else {
            return Ok(None);
        };
        StorePort::active_pair_request(&self.store, id, self.now_unix()).map_err(errors::storage)
    }

    /// Checks the code the person typed for `pending`. A wrong code answers
    /// `pairing_code_invalid` and approves nothing; the last wrong one also denies the request.
    pub(crate) fn check_approval_code(
        &mut self,
        pending: &Pending,
        typed: Option<&str>,
    ) -> Result<()> {
        let now = self.now_unix();
        match self.pairing.codes.check(&pending.id, typed, now) {
            Verdict::Right => Ok(()),
            Verdict::Missing => Err(errors::pairing_code_invalid(
                "Type the code your phone shows",
            )),
            Verdict::Malformed => Err(errors::pairing_code_invalid(
                "Type the six digits your phone shows",
            )),
            Verdict::NoCode => Err(errors::pairing_code_invalid(
                "No code is waiting for this request; pair again on the phone",
            )),
            Verdict::Wrong { left } => Err(errors::pairing_code_invalid(format!(
                "That code is not right. {left} tries left"
            ))),
            Verdict::Exhausted => {
                self.deny_after_wrong_codes(pending)?;
                Err(errors::pairing_code_invalid(
                    "Too many wrong codes. The request was denied",
                ))
            }
        }
    }
}

#[cfg(test)]
mod code_tests;
mod devices;
#[cfg(test)]
mod notice_tests;
#[cfg(test)]
mod peer_tests;
#[cfg(test)]
mod test_device;
#[cfg(test)]
mod tests;
