//! Two scripted engines and a virtual clock. An engine keeps its half of a move as the contract
//! says (section 8.2), pushes the `move.updated` events a real one does, and fails the calls a
//! case names. Every call is logged, so a case can say what the carrier sent and in what order.

use crate::{
    Error, Result,
    attachments::Upload,
    r#move::{Control, End, Inbox, Machine, Time},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use soyeht_protocol::{
    ErrorData, ErrorKind, EventName, MoveManifest, MoveState, Request, RpcError,
};
use std::{
    collections::{BTreeSet, HashMap},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
    time::Duration,
};

pub fn locked<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What one call looked like from outside.
pub struct Entry {
    pub call: String,
    pub failed: bool,
}

/// What the two engines share: the log, the clock, the person's hand, and what each says of the
/// other's state, which the real ones cannot see.
pub struct World {
    pub scenario: Value,
    pub log: Mutex<Vec<Entry>>,
    pub clock: AtomicU64,
    pub control: Mutex<Arc<Control>>,
    pub source_state: Mutex<Option<MoveState>>,
    /// A `move.start` reached the target while the source was not committed.
    pub started_early: Mutex<bool>,
    pub person: Option<(String, u64)>,
    counts: Mutex<HashMap<String, u64>>,
    /// The parameters of every request, with the label of its call.
    pub sent: Mutex<Vec<(String, Value)>>,
    /// How many ids the carrier asked for: the first names the move, the rest name its runs.
    ids: AtomicUsize,
    pub in_flight: AtomicUsize,
    pub most_in_flight: AtomicUsize,
    /// How long a part read takes, so that two can overlap.
    pub read_takes: Mutex<Duration>,
}

impl World {
    fn log(&self, call: &str, failed: bool) {
        locked(&self.log).push(Entry {
            call: call.to_owned(),
            failed,
        });
        let Some((on, count)) = &self.person else {
            return;
        };
        if on != call {
            return;
        }
        let mut counts = locked(&self.counts);
        let seen = counts.entry(call.to_owned()).or_default();
        *seen += 1;
        if *seen == *count {
            locked(&self.control).cancel();
        }
    }
}

/// The clock of a case: it moves when the carrier waits.
pub struct Clock(pub Arc<World>);

impl Time for Clock {
    fn now_ms(&self) -> u64 {
        self.0.clock.load(Ordering::SeqCst)
    }

    fn pause(&self, duration: Duration) {
        let millis = u64::try_from(duration.as_millis()).unwrap_or(u64::MAX);
        self.0.clock.fetch_add(millis, Ordering::SeqCst);
    }

    fn new_id(&self) -> String {
        let id = self.0.scenario["moveId"].as_str().unwrap();
        match self.0.ids.fetch_add(1, Ordering::SeqCst) {
            0 => id.to_owned(),
            more => format!("{id}-run-{more}"),
        }
    }
}

#[derive(Default)]
pub(super) struct State {
    pub state: Option<MoveState>,
    pub held: BTreeSet<(String, u32)>,
    pub manifest: Option<MoveManifest>,
    pub commit_seq: Option<String>,
    pub committed_at: u64,
    pub reason: Option<String>,
    pub drops: HashMap<String, u64>,
    pub flipped: bool,
}

struct Fault {
    on: String,
    action: String,
    pub reason: Option<String>,
    /// Calls that go through before the fault starts.
    skip: u64,
    left: u64,
}

pub struct Engine {
    pub(super) end: End,
    pub(super) world: Arc<World>,
    pub(super) config: Value,
    pub inbox: Inbox,
    pub(super) state: Mutex<State>,
    /// What the engine answered to each idempotency key, and to which request (contract 08, R09).
    keys: Mutex<HashMap<String, (Value, Value)>>,
    faults: Mutex<Vec<Fault>>,
    /// None for an engine that has not said what it offers.
    offers: Option<bool>,
}

/// The bytes of a part: the same for both engines, and for every run.
pub fn part_data(kind: &str, index: u32) -> Vec<u8> {
    format!("{kind}/{index}/").repeat(4).into_bytes()
}

pub fn hash_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn artifacts(scenario: &Value) -> Vec<(String, u32)> {
    let mut found: Vec<(String, u32)> = scenario["artifacts"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(kind, count)| {
            (
                kind.clone(),
                u32::try_from(count.as_u64().unwrap()).unwrap(),
            )
        })
        .collect();
    found.sort();
    found
}

pub fn manifest(scenario: &Value) -> MoveManifest {
    let artifacts: Vec<Value> = artifacts(scenario)
        .into_iter()
        .map(|(kind, count)| {
            let hashes: Vec<String> = (0..count).map(|i| hash_hex(&part_data(&kind, i))).collect();
            json!({
                "kind": kind, "bytes": (count * 16).to_string(), "sha256": hash_hex(kind.as_bytes()),
                "parts": count, "partHashes": hashes,
            })
        })
        .collect();
    serde_json::from_value(json!({
        "moveId": scenario["moveId"], "repoKey": "host/a/b", "origin": "https://host/a/b",
        "branch": "feat/x", "head": "abc", "artifacts": artifacts,
        "pane": {"name": "agent", "harness": "claude"},
        "leftBehind": {"ignored": 0, "large": {"names": [], "count": 0}, "secret": {"names": [], "count": 0}},
        "sourceName": "Laptop", "at": "2026-12-16T00:00:00Z",
    }))
    .unwrap()
}

pub(super) fn not_found(end: End) -> RpcError {
    match remote(ErrorKind::NotFound, None, end) {
        Error::Remote(error) => error,
        _ => unreachable!(),
    }
}

pub(super) fn remote(kind: ErrorKind, reason: Option<&str>, end: End) -> Error {
    Error::Remote(RpcError {
        code: -32000,
        message: "refused".to_owned(),
        data: ErrorData {
            kind,
            detail: None,
            retry_after_sec: None,
            move_reason: reason.map(|reason| serde_json::from_value(json!(reason)).unwrap()),
            side: Some(end.side()),
        },
    })
}

impl Engine {
    pub fn new(end: End, world: Arc<World>, case: &Value) -> Self {
        let name = if end == End::Source {
            "source"
        } else {
            "target"
        };
        let faults = case["faults"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|fault| fault["on"].as_str().unwrap().starts_with(name))
            .map(|fault| Fault {
                on: fault["on"].as_str().unwrap().to_owned(),
                action: fault["do"].as_str().unwrap().to_owned(),
                reason: fault["reason"].as_str().map(str::to_owned),
                skip: fault["after"].as_u64().unwrap_or(0),
                left: fault["times"].as_u64().unwrap_or(1),
            })
            .collect();
        let offers = match &case["capabilities"][name] {
            Value::String(_) => None,
            offers => Some(offers.as_bool().unwrap_or(true)),
        };
        let engine = Self {
            end,
            config: case[name].clone(),
            world,
            inbox: Inbox::default(),
            state: Mutex::new(State::default()),
            keys: Mutex::new(HashMap::new()),
            faults: Mutex::new(faults),
            offers,
        };
        engine.seed(&case["start"]);
        engine
    }

    pub(super) fn name(&self) -> &'static str {
        if self.end == End::Source {
            "source"
        } else {
            "target"
        }
    }

    fn all_parts(&self) -> BTreeSet<(String, u32)> {
        artifacts(&self.world.scenario)
            .into_iter()
            .flat_map(|(kind, count)| (0..count).map(move |i| (kind.clone(), i)))
            .collect()
    }

    fn seed(&self, start: &Value) {
        let Some(state) = start[self.name()].as_str() else {
            return;
        };
        let state: MoveState = serde_json::from_value(json!(state)).unwrap();
        let mut held = locked(&self.state);
        held.manifest = Some(manifest(&self.world.scenario));
        if self.end == End::Source
            && let Some(reason) = start["reason"].as_str()
        {
            held.reason = Some(reason.to_owned());
        }
        match state {
            MoveState::Prepared if self.end == End::Source => {
                if start["manifestSeen"].as_bool() != Some(false) {
                    let manifest = held.manifest.clone();
                    let reason = held.reason.clone();
                    self.push(
                        &mut held,
                        MoveState::Prepared,
                        json!({"manifest": manifest, "reason": reason}),
                    );
                }
            }
            MoveState::Committed => {
                held.commit_seq = Some(
                    self.world.scenario["commitSeq"]
                        .as_str()
                        .unwrap()
                        .to_owned(),
                );
            }
            MoveState::Receiving => {
                held.held = start["held"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|part| {
                        let (kind, index) = part.as_str().unwrap().split_once(' ').unwrap();
                        (kind.to_owned(), index.parse().unwrap())
                    })
                    .collect();
            }
            MoveState::Received | MoveState::Arrived | MoveState::Started => {
                held.held = self.all_parts();
            }
            _ => {}
        }
        held.state = Some(state.clone());
        if self.end == End::Source {
            *locked(&self.world.source_state) = Some(state);
        }
    }

    /// Changes the state and tells whoever listens, unless the case loses that event.
    pub(super) fn push(&self, held: &mut State, state: MoveState, extra: Value) {
        held.state = Some(state.clone());
        if self.end == End::Source {
            *locked(&self.world.source_state) = Some(state.clone());
        }
        let label = serde_json::to_value(&state).unwrap();
        let lost = self.config["lostEvents"]
            .as_array()
            .is_some_and(|lost| lost.contains(&label));
        if lost {
            return;
        }
        let mut params = json!({
            "eventId": "1", "at": "t", "moveId": self.world.scenario["moveId"],
            "side": self.name(), "state": label,
        });
        for (key, value) in extra.as_object().into_iter().flatten() {
            if !value.is_null() {
                params[key] = value.clone();
            }
        }
        self.inbox.accept(EventName::MoveUpdated, &params);
    }

    /// What the target lacks; when it lacks nothing it has received the move.
    pub(super) fn lacking(&self, held: &mut State) -> Value {
        let missing = self.missing(held);
        if missing.as_array().is_some_and(Vec::is_empty) && held.state == Some(MoveState::Receiving)
        {
            self.push(held, MoveState::Received, json!({}));
        }
        missing
    }

    fn missing(&self, held: &State) -> Value {
        let mut lacking: Vec<Value> = Vec::new();
        for (kind, count) in artifacts(&self.world.scenario) {
            let indexes: Vec<u32> = (0..count)
                .filter(|i| !held.held.contains(&(kind.clone(), *i)))
                .collect();
            if !indexes.is_empty() {
                lacking.push(json!({"artifact": kind, "indexes": indexes}));
            }
        }
        json!(lacking)
    }

    /// The fault a call meets, if its turn has come. One on the engine's name alone is of every call.
    fn fault(&self, label: &str) -> Option<(String, Option<String>)> {
        let mut faults = locked(&self.faults);
        let fault = faults
            .iter_mut()
            .find(|fault| (fault.on == label || fault.on == self.name()) && fault.left > 0)?;
        if fault.skip > 0 {
            fault.skip -= 1;
            return None;
        }
        fault.left -= 1;
        Some((fault.action.clone(), fault.reason.clone()))
    }

    /// Logs the call and applies its fault. `Ok(None)` is a call that goes through.
    fn enter(&self, label: &str, request: &Request) -> Result<Option<String>> {
        locked(&self.world.sent).push((
            label.to_owned(),
            serde_json::to_value(request).unwrap()["params"].clone(),
        ));
        let fault = self.fault(label);
        let failed = fault.is_some();
        self.world.log(label, failed);
        match fault {
            None => Ok(None),
            Some((action, reason)) => match action.as_str() {
                "disconnect" => Err(Error::Disconnected),
                "refuse" => Err(remote(ErrorKind::MoveRefused, reason.as_deref(), self.end)),
                "fail" => Err(remote(ErrorKind::InternalError, None, self.end)),
                "gone" => Err(remote(ErrorKind::NotFound, None, self.end)),
                "busy" => Err(remote(ErrorKind::PaneBusy, None, self.end)),
                other => Ok(Some(other.to_owned())),
            },
        }
    }

    fn label(&self, method: &str, request: &Request) -> String {
        let value = serde_json::to_value(request).unwrap();
        let params = &value["params"];
        match (params["artifact"].as_str(), params["index"].as_u64()) {
            (Some(kind), Some(index)) => format!("{} {method} {kind} {index}", self.name()),
            _ => format!("{} {method}", self.name()),
        }
    }

    /// What the engine does with a part: it holds it when its hash is the manifest's.
    fn put(&self, request: &Request, upload: &Upload) -> Result<Value> {
        let Request::MovePartPut(params) = request else {
            panic!("not a part");
        };
        let kind = serde_json::to_value(&params.artifact)
            .unwrap()
            .as_str()
            .unwrap()
            .to_owned();
        let mut held = locked(&self.state);
        // A move the engine cancelled, finished, or never held, is gone; one past receiving
        // rejects late parts as invalid.
        if matches!(
            held.state,
            None | Some(MoveState::Cancelled | MoveState::Started)
        ) {
            return Err(remote(ErrorKind::NotFound, None, self.end));
        }
        if !matches!(held.state, Some(MoveState::Receiving | MoveState::Received)) {
            return Err(remote(ErrorKind::InvalidParams, None, self.end));
        }
        let manifest = held.manifest.clone().unwrap();
        let expected = &manifest
            .artifacts
            .iter()
            .find(|a| serde_json::to_value(&a.kind).unwrap() == json!(kind))
            .unwrap()
            .part_hashes[params.index as usize];
        if hash_hex(&upload.bytes) != *expected || params.sha256 != *expected {
            return Err(remote(ErrorKind::InvalidParams, None, self.end));
        }
        held.held.insert((kind.clone(), params.index));
        let count = artifacts(&self.world.scenario)
            .into_iter()
            .find(|(k, _)| *k == kind)
            .unwrap()
            .1;
        let complete = (0..count).all(|i| held.held.contains(&(kind.clone(), i)));
        if complete && held.drops.get(&kind).copied().unwrap_or(0) > 0 {
            *held.drops.get_mut(&kind).unwrap() -= 1;
            held.held.retain(|(k, _)| *k != kind);
        }
        let missing = self.lacking(&mut held);
        Ok(json!({"received": held.held.len(), "missing": missing}))
    }

    /// Runs a mutation as contract 08 R09 says: a key answered before returns the first answer for
    /// the same request and `idempotency_conflict` for another; a new key runs it and keeps the
    /// answer.
    fn keyed(&self, request: &Request, run: impl FnOnce() -> Result<Value>) -> Result<Value> {
        let params = serde_json::to_value(request).unwrap()["params"].clone();
        let Some(key) = params["idempotencyKey"].as_str().map(str::to_owned) else {
            return run();
        };
        if let Some((first, answer)) = locked(&self.keys).get(&key) {
            return if *first == params {
                Ok(answer.clone())
            } else {
                Err(remote(ErrorKind::IdempotencyConflict, None, self.end))
            };
        }
        let answer = run()?;
        locked(&self.keys).insert(key, (params, answer.clone()));
        Ok(answer)
    }

    pub(super) fn info(&self, held: &State) -> Value {
        let mut info = json!({
            "moveId": self.world.scenario["moveId"], "side": self.name(),
            "state": held.state, "reason": held.reason, "commitSeq": held.commit_seq,
        });
        // An engine whose status names another commit than its event did.
        if let Some(seq) = self.config["statusCommitSeq"].as_str() {
            info["commitSeq"] = json!(seq);
        }
        if self.end == End::Target {
            let arrival = &self.world.scenario["arrival"];
            info["paneId"] = arrival["paneId"].clone();
            info["branch"] = arrival["branch"].clone();
            if held.state == Some(MoveState::Started) {
                info["continuation"] = self.config["continuation"].clone();
                info["continuation"] = if info["continuation"].is_null() {
                    json!("native")
                } else {
                    info["continuation"].clone()
                };
            }
        }
        info
    }
}

impl Machine for Engine {
    fn call(&self, request: &Request) -> Result<Value> {
        let method = serde_json::to_value(request).unwrap()["method"]
            .as_str()
            .unwrap()
            .to_owned();
        let label = self.label(&method, request);
        let after = self.enter(&label, request)?;
        let answer = self.keyed(request, || self.dispatch(request))?;
        match after.as_deref() {
            Some("lose-answer") => Err(Error::Disconnected),
            _ => Ok(answer),
        }
    }

    fn upload(&self, request: &Request, upload: &Upload) -> Result<Value> {
        let label = self.label("move.part.put", request);
        self.world.in_flight.fetch_sub(1, Ordering::SeqCst);
        self.enter(&label, request)?;
        self.keyed(request, || self.put(request, upload))
    }

    fn download(&self, request: &Request) -> Result<(Value, Vec<u8>)> {
        let label = self.label("move.part.get", request);
        let after = self.enter(&label, request)?;
        let Request::MovePartGet(params) = request else {
            panic!("not a part");
        };
        let now = self.world.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
        self.world.most_in_flight.fetch_max(now, Ordering::SeqCst);
        std::thread::sleep(*locked(&self.world.read_takes));
        let kind = serde_json::to_value(&params.artifact)
            .unwrap()
            .as_str()
            .unwrap()
            .to_owned();
        let mut bytes = part_data(&kind, params.index);
        let hash = hash_hex(&bytes);
        if after.as_deref() == Some("corrupt") {
            bytes[0] ^= 1;
        }
        let part = json!({
            "index": params.index, "bytes": bytes.len().to_string(), "sha256": hash,
            "data": {"attachmentId": "a", "mimeType": "application/octet-stream", "name": "p", "bytes": bytes.len().to_string()},
        });
        Ok((part, bytes))
    }

    fn capabilities(&self) -> Option<Vec<Value>> {
        self.offers.map(|offers| {
            if offers {
                vec![json!("session-move")]
            } else {
                Vec::new()
            }
        })
    }

    fn next_update(
        &self,
        move_id: &str,
        _within: Duration,
    ) -> Option<soyeht_protocol::MoveUpdatedEvent> {
        self.inbox.next(move_id, Duration::ZERO)
    }

    fn prepared_manifest(&self, move_id: &str) -> Option<MoveManifest> {
        self.inbox.manifest(move_id)
    }
}

/// The two engines of a case and what they share.
pub struct Rig {
    pub world: Arc<World>,
    pub source: Engine,
    pub target: Engine,
}

impl Rig {
    pub fn new(scenario: &Value, case: &Value) -> Self {
        let person = case["person"]["cancelAfter"].as_object().map(|after| {
            (
                after["call"].as_str().unwrap().to_owned(),
                after["count"].as_u64().unwrap(),
            )
        });
        let world = Arc::new(World {
            scenario: scenario.clone(),
            log: Mutex::new(Vec::new()),
            clock: AtomicU64::new(0),
            control: Mutex::new(Arc::new(Control::default())),
            source_state: Mutex::new(None),
            started_early: Mutex::new(false),
            person,
            counts: Mutex::new(HashMap::new()),
            sent: Mutex::new(Vec::new()),
            ids: AtomicUsize::new(0),
            in_flight: AtomicUsize::new(0),
            most_in_flight: AtomicUsize::new(0),
            read_takes: Mutex::new(Duration::ZERO),
        });
        let target = Engine::new(End::Target, Arc::clone(&world), case);
        for (kind, times) in case["target"]["dropArtifact"]
            .as_object()
            .into_iter()
            .flatten()
        {
            locked(&target.state)
                .drops
                .insert(kind.clone(), times.as_u64().unwrap());
        }
        Self {
            source: Engine::new(End::Source, Arc::clone(&world), case),
            target,
            world,
        }
    }
}
