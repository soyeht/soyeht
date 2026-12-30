//! IO boundaries used by engine rules.
//!
//! The composition root supplies the durable store, process supervisor and
//! wall clock. Rule helpers depend on these traits so their decisions can be
//! exercised without opening a database, socket or child process.

use crate::agents::state::State;
use serde::de::DeserializeOwned;
use serde_json::Value;
use soyeht_protocol::{
    PaneTranscriptResult, ProbeCapability, PromptItem, TranscriptMessage, Workspace,
};
use soyeht_ptyd::wire::{Request, Response, Spawn};
use soyeht_store::domain::FinishedInput;
use soyeht_store::web::{WebPermissionRequest, WebSessionGrant};
use soyeht_store::{
    agents::{AgentModelRefusal, HarnessReadiness, NativeRequest, Outgoing},
    avatars::Persona,
    database::{Change, Mutation, Result as StoreResult, Store},
    domain::{ClientFocus, DeviceIdentity, IdempotencyReceipt, InputIntent, PaneRecord},
};

pub trait Clock: Send + Sync {
    fn now_ms(&self) -> i64;

    /// The time that passed for the engine, from a start of its own: a step of the clock does not
    /// move it, and where the system says so a sleep does not either. Short waits are measured
    /// with it. A clock that has only one time answers that one.
    fn uptime_ms(&self) -> i64 {
        self.now_ms()
    }

    fn now_unix(&self) -> i64 {
        self.now_ms().div_euclid(1_000)
    }

    fn timestamp(&self) -> String {
        crate::model::timestamp_of(self.now_ms())
    }
}

#[derive(Debug, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_ms(&self) -> i64 {
        chrono::Utc::now().timestamp_millis()
    }

    fn uptime_ms(&self) -> i64 {
        static START: std::sync::LazyLock<std::time::Instant> =
            std::sync::LazyLock::new(std::time::Instant::now);
        i64::try_from(START.elapsed().as_millis()).unwrap_or(i64::MAX)
    }
}

pub trait SupervisorPort: Send {
    fn request(&mut self, request: Request) -> soyeht_ptyd::Result<Response>;
    fn supervisor_id(&self) -> &str;
    fn supervisor_generation(&self) -> u32;
    /// Whether the supervisor listed `feature` in its welcome. A link that was not made by a
    /// welcome (a test double) lists none.
    fn supports(&self, _feature: &str) -> bool {
        false
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortScanObservation {
    pub listeners: Vec<u8>,
    pub directories: Vec<u8>,
}

/// Why a port scan produced no observation. An empty listener list is a real
/// observation (nothing listens), never one of these.
#[derive(Debug)]
pub enum PortScanError {
    /// The scanner did not run to completion: it did not start, timed out, outgrew
    /// its byte budget or could not be read.
    Process(soyeht_process::Error),
    /// The scanner ran and exited with a failure its output does not explain away.
    Failed { code: Option<i32>, detail: String },
    /// The scanner's output could not be read as a listener table.
    Unreadable(soyeht_web::Error),
    /// This system has no way to list local servers (see [`PortScanPort::unavailable`]).
    Unsupported(&'static str),
}

impl std::fmt::Display for PortScanError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Process(error) => write!(formatter, "port scanner did not finish: {error}"),
            Self::Failed {
                code: Some(code),
                detail,
            } => {
                write!(
                    formatter,
                    "port scanner exited with status {code}: {detail}"
                )
            }
            Self::Failed { code: None, detail } => {
                write!(formatter, "port scanner was stopped by a signal: {detail}")
            }
            Self::Unreadable(error) => write!(formatter, "port scanner output unreadable: {error}"),
            Self::Unsupported(reason) => formatter.write_str(reason),
        }
    }
}

impl std::error::Error for PortScanError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Process(error) => Some(error),
            Self::Unreadable(error) => Some(error),
            Self::Failed { .. } | Self::Unsupported(_) => None,
        }
    }
}

pub trait PortScanPort: Send {
    /// Why this system cannot list local servers; `None` where it can. A system that cannot is
    /// never scanned, and asking for the list is answered with `platform_unsupported`.
    fn unavailable(&self) -> Option<&'static str> {
        None
    }

    fn scan(&mut self) -> Result<PortScanObservation, PortScanError>;
}

pub fn call_supervisor(
    supervisor: &mut (impl SupervisorPort + ?Sized),
    request: Request,
) -> crate::errors::Result<Response> {
    match supervisor.request(request) {
        Ok(Response::Error { kind, message }) => Err(crate::errors::Error::Supervisor(
            soyeht_ptyd::Error::Remote { kind, message },
        )),
        Ok(response) => Ok(response),
        Err(error) => Err(crate::errors::Error::Supervisor(error)),
    }
}

/// The store surface read by engine rules.
///
/// Atomic change functions still receive the store's opaque [`Change`]. That
/// capability exposes named domain operations, never a driver connection.
pub trait StorePort {
    fn store_id(&self) -> &str;

    fn mutate<F>(
        &mut self,
        scope: &str,
        key: &str,
        fingerprint: &str,
        apply: F,
    ) -> StoreResult<Mutation>
    where
        F: FnOnce(&Change<'_>) -> StoreResult<(Value, Vec<(String, Value)>)>;

    fn mutate_as<F>(
        &mut self,
        scope: &str,
        key: &str,
        fingerprint: &str,
        actor: Option<&Value>,
        apply: F,
    ) -> StoreResult<Mutation>
    where
        F: FnOnce(&Change<'_>) -> StoreResult<(Value, Vec<(String, Value)>)>;

    fn workspace(&self, id: &str) -> StoreResult<Option<Workspace>>;
    fn panes(&self) -> StoreResult<Vec<PaneRecord>>;
    fn setting(&self, key: &str) -> StoreResult<Option<Value>>;
    fn input_intent(&self, scope: &str, key: &str) -> StoreResult<Option<InputIntent>>;
    fn finish_inputs(
        &mut self,
        finished: &[FinishedInput],
        intent: Option<(&str, &str, &InputIntent)>,
    ) -> StoreResult<()>;
    fn input_intent_operation_pending(&self, operation_key: &str) -> StoreResult<bool>;
    fn pane_launch(&self, pane_id: &str) -> StoreResult<Option<Spawn>>;
    fn has_pane_launch(&self, pane_id: &str) -> StoreResult<bool>;
    fn client_focus(&self, scope: &str) -> StoreResult<Option<ClientFocus>>;
    fn idempotency_receipt(
        &self,
        scope: &str,
        key: &str,
    ) -> StoreResult<Option<IdempotencyReceipt>>;
    fn device_identity(&self, token_hash: &[u8]) -> StoreResult<Option<DeviceIdentity>>;
    fn active_pair_requests<T: DeserializeOwned>(&self, now: i64) -> StoreResult<Vec<T>>;
    fn active_pair_request<T: DeserializeOwned>(
        &self,
        id: &str,
        now: i64,
    ) -> StoreResult<Option<T>>;
    fn active_pair_windows(&self, now: i64) -> StoreResult<Vec<(String, i64)>>;
    fn pair_window_active(&self, code: &str, now: i64) -> StoreResult<bool>;
    fn device<T: DeserializeOwned>(&self, id: &str) -> StoreResult<Option<T>>;
    fn agent_runtime(&self, pane: &str) -> StoreResult<Option<State>>;
    /// The persona of the workspace's avatar (ADR 0166), for the session of its avatar pane.
    fn avatar_persona(&self, workspace_id: &str) -> StoreResult<Option<Persona>>;
    fn agent_queue(&self, pane: &str) -> StoreResult<Vec<PromptItem>>;
    fn agent_open_requests(&self, pane: &str) -> StoreResult<Vec<NativeRequest>>;
    fn agent_request(&self, request_id: &str) -> StoreResult<Option<NativeRequest>>;
    fn agent_request_at(
        &self,
        pane: &str,
        generation: u32,
        sequence: u64,
    ) -> StoreResult<Option<NativeRequest>>;
    fn agent_outbox(&self, pane: &str) -> StoreResult<Vec<Outgoing>>;
    fn agent_outgoing(&self, operation_key: &str) -> StoreResult<Option<Outgoing>>;
    fn agent_message(&self, pane: &str, sequence: u64) -> StoreResult<Option<TranscriptMessage>>;
    fn agent_transcript(
        &self,
        pane: &str,
        before: Option<u64>,
        limit: usize,
    ) -> StoreResult<PaneTranscriptResult>;
    fn agent_probe(&self, fingerprint: &str, method: &str) -> StoreResult<Option<ProbeCapability>>;
    fn harness_readiness(&self, harness: &str) -> StoreResult<Option<HarnessReadiness>>;
    fn agent_model_refusals(&self, harness: &str) -> StoreResult<Vec<AgentModelRefusal>>;
    /// The protocol sign-in method the person chose for a harness (ADR 0100).
    fn harness_sign_in(&self, harness: &str) -> StoreResult<Option<String>>;
    fn web_session_grant(
        &self,
        workspace_id: &str,
        domain: &str,
        task_id: Option<&str>,
    ) -> StoreResult<Option<WebSessionGrant>>;
    fn open_web_permissions(&self) -> StoreResult<Vec<WebPermissionRequest>>;
    fn open_web_session_permissions_for_site(
        &self,
        workspace_id: &str,
        domain: &str,
    ) -> StoreResult<Vec<WebPermissionRequest>>;
    fn web_permission_request(&self, request_id: &str)
    -> StoreResult<Option<WebPermissionRequest>>;
    fn expired_web_permissions(&self, now_ms: i64) -> StoreResult<Vec<WebPermissionRequest>>;
}

impl StorePort for Store {
    fn store_id(&self) -> &str {
        &self.db_id
    }

    fn mutate<F>(
        &mut self,
        scope: &str,
        key: &str,
        fingerprint: &str,
        apply: F,
    ) -> StoreResult<Mutation>
    where
        F: FnOnce(&Change<'_>) -> StoreResult<(Value, Vec<(String, Value)>)>,
    {
        Store::mutate(self, scope, key, fingerprint, apply)
    }

    fn mutate_as<F>(
        &mut self,
        scope: &str,
        key: &str,
        fingerprint: &str,
        actor: Option<&Value>,
        apply: F,
    ) -> StoreResult<Mutation>
    where
        F: FnOnce(&Change<'_>) -> StoreResult<(Value, Vec<(String, Value)>)>,
    {
        Store::mutate_as(self, scope, key, fingerprint, actor, apply)
    }

    fn workspace(&self, id: &str) -> StoreResult<Option<Workspace>> {
        Store::workspace(self, id)
    }

    fn panes(&self) -> StoreResult<Vec<PaneRecord>> {
        Store::panes(self)
    }

    fn setting(&self, key: &str) -> StoreResult<Option<Value>> {
        Store::setting(self, key)
    }

    fn input_intent(&self, scope: &str, key: &str) -> StoreResult<Option<InputIntent>> {
        Store::input_intent(self, scope, key)
    }

    fn finish_inputs(
        &mut self,
        finished: &[FinishedInput],
        intent: Option<(&str, &str, &InputIntent)>,
    ) -> StoreResult<()> {
        Store::finish_inputs(self, finished, intent)
    }

    fn input_intent_operation_pending(&self, operation_key: &str) -> StoreResult<bool> {
        Store::input_intent_operation_pending(self, operation_key)
    }

    fn pane_launch(&self, pane_id: &str) -> StoreResult<Option<Spawn>> {
        Store::pane_launch(self, pane_id)
    }

    fn has_pane_launch(&self, pane_id: &str) -> StoreResult<bool> {
        Store::has_pane_launch(self, pane_id)
    }

    fn client_focus(&self, scope: &str) -> StoreResult<Option<ClientFocus>> {
        Store::client_focus(self, scope)
    }

    fn idempotency_receipt(
        &self,
        scope: &str,
        key: &str,
    ) -> StoreResult<Option<IdempotencyReceipt>> {
        Store::idempotency_receipt(self, scope, key)
    }

    fn device_identity(&self, token_hash: &[u8]) -> StoreResult<Option<DeviceIdentity>> {
        Store::device_identity(self, token_hash)
    }

    fn active_pair_requests<T: DeserializeOwned>(&self, now: i64) -> StoreResult<Vec<T>> {
        Store::active_pair_requests(self, now)
    }

    fn active_pair_request<T: DeserializeOwned>(
        &self,
        id: &str,
        now: i64,
    ) -> StoreResult<Option<T>> {
        Store::active_pair_request(self, id, now)
    }

    fn active_pair_windows(&self, now: i64) -> StoreResult<Vec<(String, i64)>> {
        Store::active_pair_windows(self, now)
    }

    fn pair_window_active(&self, code: &str, now: i64) -> StoreResult<bool> {
        Store::pair_window_active(self, code, now)
    }

    fn device<T: DeserializeOwned>(&self, id: &str) -> StoreResult<Option<T>> {
        Store::device(self, id)
    }

    fn agent_runtime(&self, pane: &str) -> StoreResult<Option<State>> {
        soyeht_store::agents::runtime(self, pane)
    }

    fn avatar_persona(&self, workspace_id: &str) -> StoreResult<Option<Persona>> {
        soyeht_store::avatars::persona(self, workspace_id)
    }

    fn agent_queue(&self, pane: &str) -> StoreResult<Vec<PromptItem>> {
        soyeht_store::agents::queue(self, pane)
    }

    fn agent_open_requests(&self, pane: &str) -> StoreResult<Vec<NativeRequest>> {
        soyeht_store::agents::open_requests(self, pane)
    }

    fn agent_request(&self, request_id: &str) -> StoreResult<Option<NativeRequest>> {
        soyeht_store::agents::request(self, request_id)
    }

    fn agent_request_at(
        &self,
        pane: &str,
        generation: u32,
        sequence: u64,
    ) -> StoreResult<Option<NativeRequest>> {
        soyeht_store::agents::request_at(self, pane, generation, sequence)
    }

    fn agent_outbox(&self, pane: &str) -> StoreResult<Vec<Outgoing>> {
        soyeht_store::agents::outbox(self, pane)
    }

    fn agent_outgoing(&self, operation_key: &str) -> StoreResult<Option<Outgoing>> {
        soyeht_store::agents::outgoing(self, operation_key)
    }

    fn agent_message(&self, pane: &str, sequence: u64) -> StoreResult<Option<TranscriptMessage>> {
        soyeht_store::agents::message(self, pane, sequence)
    }

    fn agent_transcript(
        &self,
        pane: &str,
        before: Option<u64>,
        limit: usize,
    ) -> StoreResult<PaneTranscriptResult> {
        soyeht_store::agents::transcript(self, pane, before, limit)
    }

    fn agent_probe(&self, fingerprint: &str, method: &str) -> StoreResult<Option<ProbeCapability>> {
        soyeht_store::agents::probe(self, fingerprint, method)
    }

    fn harness_readiness(&self, harness: &str) -> StoreResult<Option<HarnessReadiness>> {
        soyeht_store::agents::harness_readiness(self, harness)
    }

    fn agent_model_refusals(&self, harness: &str) -> StoreResult<Vec<AgentModelRefusal>> {
        soyeht_store::agents::model_refusals(self, harness)
    }

    fn harness_sign_in(&self, harness: &str) -> StoreResult<Option<String>> {
        soyeht_store::harness_sign_in::chosen(self, harness)
    }

    fn web_session_grant(
        &self,
        workspace_id: &str,
        domain: &str,
        task_id: Option<&str>,
    ) -> StoreResult<Option<WebSessionGrant>> {
        Store::web_session_grant(self, workspace_id, domain, task_id)
    }

    fn open_web_permissions(&self) -> StoreResult<Vec<WebPermissionRequest>> {
        Store::open_web_permissions(self)
    }

    fn open_web_session_permissions_for_site(
        &self,
        workspace_id: &str,
        domain: &str,
    ) -> StoreResult<Vec<WebPermissionRequest>> {
        Store::open_web_session_permissions_for_site(self, workspace_id, domain)
    }

    fn web_permission_request(
        &self,
        request_id: &str,
    ) -> StoreResult<Option<WebPermissionRequest>> {
        Store::web_permission_request(self, request_id)
    }

    fn expired_web_permissions(&self, now_ms: i64) -> StoreResult<Vec<WebPermissionRequest>> {
        Store::expired_web_permissions(self, now_ms)
    }
}

#[cfg(test)]
pub(crate) mod testing;
