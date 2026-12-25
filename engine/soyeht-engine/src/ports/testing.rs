use super::*;
use crate::{
    errors,
    tasks::worktree::{CleanOutcome, PreparedWorktree, WorktreePort},
};
use soyeht_store::database::Error as StoreError;
use std::{
    collections::{BTreeMap, VecDeque},
    path::{Path, PathBuf},
};

#[derive(Debug)]
pub struct FixedClock(pub i64);

impl Clock for FixedClock {
    fn now_ms(&self) -> i64 {
        self.0
    }
}

/// A machine with nothing listening.
pub struct EmptyPortScan;

impl PortScanPort for EmptyPortScan {
    fn scan(&mut self) -> Result<PortScanObservation, PortScanError> {
        Ok(PortScanObservation {
            listeners: Vec::new(),
            directories: Vec::new(),
        })
    }
}

#[derive(Default)]
pub struct FakeSupervisor {
    pub requests: Vec<Value>,
    pub responses: VecDeque<soyeht_ptyd::Result<Response>>,
    pub id: String,
    pub generation: u32,
}

impl SupervisorPort for FakeSupervisor {
    fn request(&mut self, request: Request) -> soyeht_ptyd::Result<Response> {
        self.requests.push(serde_json::to_value(request)?);
        self.responses
            .pop_front()
            .unwrap_or(Err(soyeht_ptyd::Error::InvalidResponse))
    }

    fn supervisor_id(&self) -> &str {
        &self.id
    }

    fn supervisor_generation(&self) -> u32 {
        self.generation
    }
}

#[derive(Default)]
pub struct MemoryStore {
    pub workspaces: BTreeMap<String, Workspace>,
    pub settings: BTreeMap<String, Value>,
    pub intents: BTreeMap<(String, String), InputIntent>,
    pub input_writes: Vec<(usize, bool)>,
    pub pair_requests: BTreeMap<String, Value>,
    pub pair_windows: BTreeMap<String, i64>,
    pub open_requests: BTreeMap<String, Vec<NativeRequest>>,
    pub probes: BTreeMap<(String, String), ProbeCapability>,
    pub harness_readiness: BTreeMap<String, HarnessReadiness>,
    pub model_refusals: BTreeMap<(String, String), AgentModelRefusal>,
    pub sign_ins: BTreeMap<String, String>,
}

impl StorePort for MemoryStore {
    fn store_id(&self) -> &str {
        "memory-store"
    }

    fn mutate<F>(
        &mut self,
        _scope: &str,
        _key: &str,
        _fingerprint: &str,
        _apply: F,
    ) -> StoreResult<Mutation>
    where
        F: FnOnce(&Change<'_>) -> StoreResult<(Value, Vec<(String, Value)>)>,
    {
        Err(StoreError::TestFixture("fake transaction not configured"))
    }

    fn mutate_as<F>(
        &mut self,
        _scope: &str,
        _key: &str,
        _fingerprint: &str,
        _actor: Option<&Value>,
        _apply: F,
    ) -> StoreResult<Mutation>
    where
        F: FnOnce(&Change<'_>) -> StoreResult<(Value, Vec<(String, Value)>)>,
    {
        Err(StoreError::TestFixture("fake transaction not configured"))
    }

    fn workspace(&self, id: &str) -> StoreResult<Option<Workspace>> {
        Ok(self.workspaces.get(id).cloned())
    }

    fn panes(&self) -> StoreResult<Vec<PaneRecord>> {
        Ok(Vec::new())
    }

    fn setting(&self, key: &str) -> StoreResult<Option<Value>> {
        Ok(self.settings.get(key).cloned())
    }

    fn input_intent(&self, scope: &str, key: &str) -> StoreResult<Option<InputIntent>> {
        Ok(self.intents.get(&(scope.into(), key.into())).cloned())
    }

    fn finish_inputs(
        &mut self,
        outcomes: &[FinishedInput],
        next: Option<(&str, &str, &InputIntent)>,
    ) -> StoreResult<()> {
        self.input_writes.push((outcomes.len(), next.is_some()));
        for o in outcomes {
            self.intents.remove(&(o.scope.clone(), o.key.clone()));
        }
        let new = next.map(|(s, k, intent)| ((s.into(), k.into()), intent.clone()));
        self.intents.extend(new);
        Ok(())
    }

    fn input_intent_operation_pending(&self, operation_key: &str) -> StoreResult<bool> {
        Ok(self
            .intents
            .values()
            .any(|intent| intent.operation_key == operation_key))
    }

    fn pane_launch(&self, _pane_id: &str) -> StoreResult<Option<Spawn>> {
        Ok(None)
    }

    fn has_pane_launch(&self, _pane_id: &str) -> StoreResult<bool> {
        Ok(false)
    }

    fn client_focus(&self, _scope: &str) -> StoreResult<Option<ClientFocus>> {
        Ok(None)
    }

    fn idempotency_receipt(
        &self,
        _scope: &str,
        _key: &str,
    ) -> StoreResult<Option<IdempotencyReceipt>> {
        Ok(None)
    }

    fn device_identity(&self, _token_hash: &[u8]) -> StoreResult<Option<DeviceIdentity>> {
        Ok(None)
    }

    fn active_pair_requests<T: DeserializeOwned>(&self, now: i64) -> StoreResult<Vec<T>> {
        self.pair_requests
            .values()
            .filter(|value| {
                value["expires"]
                    .as_i64()
                    .is_some_and(|expires| expires > now)
            })
            .cloned()
            .map(|value| serde_json::from_value(value).map_err(Into::into))
            .collect()
    }

    fn active_pair_request<T: DeserializeOwned>(
        &self,
        id: &str,
        now: i64,
    ) -> StoreResult<Option<T>> {
        self.pair_requests
            .get(id)
            .filter(|value| {
                value["expires"]
                    .as_i64()
                    .is_some_and(|expires| expires > now)
            })
            .cloned()
            .map(|value| serde_json::from_value(value).map_err(Into::into))
            .transpose()
    }

    fn active_pair_windows(&self, now: i64) -> StoreResult<Vec<(String, i64)>> {
        let open = self.pair_windows.iter().filter(|(_, at)| **at > now);
        Ok(open.map(|(code, at)| (code.clone(), *at)).collect())
    }

    fn pair_window_active(&self, code: &str, now: i64) -> StoreResult<bool> {
        Ok(self
            .pair_windows
            .get(code)
            .is_some_and(|expires| *expires > now))
    }

    fn device<T: DeserializeOwned>(&self, _id: &str) -> StoreResult<Option<T>> {
        Ok(None)
    }

    fn agent_runtime(&self, _pane: &str) -> StoreResult<Option<State>> {
        Ok(None)
    }

    fn avatar_persona(&self, _workspace_id: &str) -> StoreResult<Option<Persona>> {
        Ok(None)
    }

    fn agent_queue(&self, _pane: &str) -> StoreResult<Vec<PromptItem>> {
        Ok(Vec::new())
    }

    fn agent_open_requests(&self, pane: &str) -> StoreResult<Vec<NativeRequest>> {
        Ok(self.open_requests.get(pane).cloned().unwrap_or_default())
    }

    fn agent_request(&self, request_id: &str) -> StoreResult<Option<NativeRequest>> {
        Ok(self
            .open_requests
            .values()
            .flatten()
            .find(|request| request.request_id == request_id)
            .cloned())
    }

    fn agent_request_at(
        &self,
        pane: &str,
        generation: u32,
        sequence: u64,
    ) -> StoreResult<Option<NativeRequest>> {
        Ok(self.open_requests.get(pane).and_then(|requests| {
            requests
                .iter()
                .find(|request| request.generation == generation && request.source_seq == sequence)
                .cloned()
        }))
    }

    fn agent_outbox(&self, _pane: &str) -> StoreResult<Vec<Outgoing>> {
        Ok(Vec::new())
    }

    fn agent_outgoing(&self, _operation_key: &str) -> StoreResult<Option<Outgoing>> {
        Ok(None)
    }

    fn agent_message(&self, _pane: &str, _sequence: u64) -> StoreResult<Option<TranscriptMessage>> {
        Ok(None)
    }

    fn agent_transcript(
        &self,
        _pane: &str,
        _before: Option<u64>,
        _limit: usize,
    ) -> StoreResult<PaneTranscriptResult> {
        Ok(PaneTranscriptResult {
            items: Vec::new(),
            next_cursor: None,
        })
    }

    fn agent_probe(&self, fingerprint: &str, method: &str) -> StoreResult<Option<ProbeCapability>> {
        Ok(self
            .probes
            .get(&(fingerprint.into(), method.into()))
            .cloned())
    }

    fn harness_readiness(&self, harness: &str) -> StoreResult<Option<HarnessReadiness>> {
        Ok(self.harness_readiness.get(harness).cloned())
    }

    fn agent_model_refusals(&self, harness: &str) -> StoreResult<Vec<AgentModelRefusal>> {
        Ok(self
            .model_refusals
            .values()
            .filter(|refusal| refusal.harness_id == harness)
            .cloned()
            .collect())
    }

    fn harness_sign_in(&self, harness: &str) -> StoreResult<Option<String>> {
        Ok(self.sign_ins.get(harness).cloned())
    }

    fn web_session_grant(
        &self,
        _workspace_id: &str,
        _domain: &str,
        _task_id: Option<&str>,
    ) -> StoreResult<Option<WebSessionGrant>> {
        Ok(None)
    }

    fn open_web_permission(
        &self,
        _pane_id: &str,
        _kind: &soyeht_protocol::PermissionRequestKind,
        _domain: &str,
        _task_id: Option<&str>,
    ) -> StoreResult<Option<WebPermissionRequest>> {
        Ok(None)
    }

    fn web_permission_request(
        &self,
        _request_id: &str,
    ) -> StoreResult<Option<WebPermissionRequest>> {
        Ok(None)
    }

    fn web_permission_for_operation(
        &self,
        _pane_id: &str,
        _kind: &soyeht_protocol::PermissionRequestKind,
        _operation_key: &str,
    ) -> StoreResult<Option<WebPermissionRequest>> {
        Ok(None)
    }

    fn expired_web_permissions(&self, _now_ms: i64) -> StoreResult<Vec<WebPermissionRequest>> {
        Ok(Vec::new())
    }
}

/// Fails the first `failures` times it has to make a worktree.
pub struct Worktrees {
    pub failures: u32,
}

impl WorktreePort for Worktrees {
    fn prepare(&mut self, _: &Path, branch: &str) -> errors::Result<PreparedWorktree> {
        if self.failures > 0 {
            self.failures -= 1;
            return Err(errors::worktree_unavailable("no room"));
        }
        Ok(PreparedWorktree {
            path: "/work/task".into(),
            branch: branch.into(),
        })
    }

    fn prepare_received(&mut self, _: &Path, _: &str) -> errors::Result<PreparedWorktree> {
        unreachable!("a dispatch receives nothing")
    }

    fn locate(&mut self, _: &Path, _: &str) -> errors::Result<Option<PathBuf>> {
        unreachable!("a dispatch does not ask")
    }

    fn clean(&mut self, _: &Path, _: &Path, _: &str) -> errors::Result<CleanOutcome> {
        Ok(CleanOutcome {
            cleaned: true,
            reason: None,
        })
    }
}
