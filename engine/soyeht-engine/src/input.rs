use crate::{
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
    input_receipts::{MESSAGE_OPERATION, Waiting, operation_keys},
    offload::Offload,
    ports::StorePort,
    supervisor_handle::{self, Carried, Supervisor, Turn},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use soyeht_protocol::{
    client_policy::{
        TERMINAL_INPUT_RETRY_CEILING_MS, TERMINAL_INPUT_RETRY_DELAY_MS, TERMINAL_INPUT_STALL_MS,
    },
    method::PANE_INPUT,
};
use soyeht_ptyd::wire::{Request, Response};
use soyeht_store::domain::{FinishedInput, InputIntent};
use std::time::{Duration, Instant};
use uuid::Uuid;

/// What an input whose supervisor does not answer in time is failed with.
const TIMED_OUT: &str = "Supervisor input timed out";

/// The most the writes of one message may take in all, well inside the deadline of the request.
const WRITE_BUDGET: Duration = Duration::from_secs(10);

/// The operation key of the input `key`: the one of its intent when a retry finds it, or a new
/// intent, recorded together with the outcomes that wait for a write (they are taken out of
/// `waiting`, and their operation keys returned to be confirmed).
fn resolve_intent(
    store: &mut impl StorePort,
    waiting: &mut Vec<Waiting>,
    (scope, key): (&str, &str),
    intent: InputIntent,
) -> Result<(String, Vec<String>)> {
    let prior = store.input_intent(scope, key).map_err(errors::storage)?;
    if let Some(prior) = prior {
        if prior.fingerprint != intent.fingerprint {
            return Err(errors::idempotency_conflict(
                "Input key reused with different content",
            ));
        }
        if prior.supervisor_id != intent.supervisor_id || prior.instance_id != intent.instance_id {
            return Err(errors::resync_required(
                "Previous input outcome is unknown; it will not be repeated in a replacement shell",
            ));
        }
        return Ok((prior.operation_key, Vec::new()));
    }
    let finished: Vec<_> = waiting
        .iter()
        .map(|waiting| waiting.finished().clone())
        .collect();
    store
        .finish_inputs(&finished, Some((scope, key, &intent)))
        .map_err(errors::storage)?;
    Ok((
        intent.operation_key,
        operation_keys(std::mem::take(waiting)),
    ))
}

/// Who an input is typed for: what its key is kept under and what its receipt names.
#[derive(Clone, Copy)]
pub(crate) enum Typist<'a> {
    /// The client of this connection.
    Client(&'a str),
    /// The engine itself, for a message an agent sent to the harness of a terminal pane.
    Engine,
}

/// What the keys of the messages the engine types for agents are kept under: no client has it.
const ENGINE_SCOPE: &str = "engine:terminal-message";

impl Typist<'_> {
    fn scope(self, core: &Core) -> String {
        match self {
            Self::Client(connection) => core.clients[connection].scope.clone(),
            Self::Engine => ENGINE_SCOPE.to_owned(),
        }
    }

    /// The actor of the receipt; the engine's own has none.
    fn actor(self, core: &Core) -> Result<Value> {
        match self {
            Self::Client(connection) => core.actor_json(connection),
            Self::Engine => Ok(Value::Null),
        }
    }
}

impl Core {
    /// `pane.input`: the durable intent is recorded under the lock, the bytes go to the
    /// supervisor with no lock, and the receipt is made durable under it (ADR 0117). The
    /// connection answers its next request only after this one, so inputs keep their order.
    pub fn pane_input(&mut self, connection: &str, params: &Value) -> Result<Outcome> {
        let id = errors::param_str(params, "paneId")?;
        let typist = Typist::Client(connection);
        let target = self.input_target(typist, id)?;
        let scope = typist.scope(self);
        let key = errors::param_str(params, "idempotencyKey")?.to_owned();
        let fingerprint = STANDARD.encode(crate::auth::token_hash(
            &json!([PANE_INPUT, params]).to_string(),
        ));
        let bytes = errors::param_str(params, "bytes")?.to_owned();
        // A retry that reaches the engine before the receipt is durable gets the queued outcome:
        // the supervisor confirmation may already be on its way, so writing again could repeat it.
        if let Some(waiting) = self.queued_input_outcome(&scope, &key) {
            if waiting.fingerprint != fingerprint {
                return Err(reused());
            }
            return Ok(Outcome::Reply(waiting.result.clone()));
        }
        let operation = Uuid::new_v4().to_string();
        let input = self.begin_input(typist, id, target, (key, fingerprint, operation), &bytes)?;
        let request = Request::Input {
            instance_id: input.instance_id.clone(),
            bytes,
            operation_key: input.receipt.operation_key.clone(),
            fingerprint: input.receipt.fingerprint.clone(),
        };
        Ok(input.write(
            move |link, turn, carried| link.send_input(turn, carried, request),
            |taken| json!({"acceptedBytes":taken}),
        ))
    }

    /// What goes before any write of an input, under the lock that checked it: its durable
    /// intent, the end of the question it may answer, and its place in the order of its process.
    fn begin_input(
        &mut self,
        typist: Typist,
        pane_id: &str,
        (instance_id, supervisor_id): (String, String),
        (key, fingerprint, operation_key): (String, String, String),
        bytes: &str,
    ) -> Result<Input> {
        let scope = typist.scope(self);
        let actor = typist.actor(self)?;
        // Before the intent: with no supervisor nothing is sent, and the key may be tried again.
        let link = self.supervisor()?;
        // The durable intent precedes the irreversible supervisor write. Only
        // a digest is retained; input bytes may contain credentials.
        let (operation_key, recorded) = resolve_intent(
            &mut self.store,
            &mut self.input_receipts,
            (&scope, &key),
            InputIntent {
                fingerprint: fingerprint.clone(),
                operation_key,
                supervisor_id,
                instance_id: instance_id.clone(),
            },
        )?;
        self.confirm_inputs(recorded);
        // Whatever question the harness of the pane showed is over once input reaches it.
        crate::rendered_view::input_sent(self, pane_id, bytes);
        // The input reaches the supervisor after every send to this process that was made
        // before it, from whichever thread: the queued ones go in front of it, and its turn
        // follows the sends already on their way (and the inputs dispatched before it).
        let carried = self.take_later_for(&instance_id);
        let turn = self.turn(&[&instance_id]);
        Ok(Input {
            receipt: Receipt {
                scope,
                key,
                fingerprint,
                actor,
                operation_key,
            },
            instance_id,
            link,
            carried,
            turn,
        })
    }

    /// The process an input to the pane `id` goes to, and its supervisor: an open terminal pane
    /// that no move holds. A client's typing ends the size another device holds of the pane.
    fn input_target(&mut self, typist: Typist, id: &str) -> Result<(String, String)> {
        let saved = self
            .panes
            .get(id)
            .filter(|p| !p.stored.closed)
            .ok_or_else(|| errors::not_found("Pane not found"))?
            .stored
            .clone();
        crate::moves::refuse_busy(&saved.pane)?;
        if saved.pane.mode != soyeht_protocol::PaneMode::Terminal {
            return Err(errors::invalid("Raw input requires a terminal pane"));
        }
        if let Typist::Client(connection) = typist {
            crate::pane_size::computer_acted(self, connection, id);
        }
        let instance = saved
            .instance_id
            .ok_or_else(|| errors::pane_busy("Pane is recovering"))?;
        let supervisor = errors::invariant(
            saved.supervisor_id,
            "Terminal process has no adopted supervisor",
        )?;
        Ok((instance, supervisor))
    }

    /// What a retry of the message `key` is answered with: the outcome of the first one, or that
    /// it is not known. A message is never typed a second time, so one whose outcome is not known
    /// (it is being typed, or the engine ended while it was) is left to the person, who sees in the
    /// view whether it arrived.
    pub(crate) fn typed_before(
        &self,
        typist: Typist,
        key: &str,
        fingerprint: &str,
    ) -> Result<Option<Value>> {
        let scope = &typist.scope(self);
        if let Some(waiting) = self.queued_input_outcome(scope, key) {
            return (waiting.fingerprint == fingerprint)
                .then(|| Some(waiting.result.clone()))
                .ok_or_else(reused);
        }
        // A request's own durable outcome is answered before it gets here; the engine's is not.
        if let Some(recorded) =
            StorePort::idempotency_receipt(&self.store, scope, key).map_err(errors::storage)?
        {
            return (recorded.fingerprint == fingerprint)
                .then_some(Some(recorded.result))
                .ok_or_else(reused);
        }
        match self
            .store
            .input_intent(scope, key)
            .map_err(errors::storage)?
        {
            None => Ok(None),
            Some(prior) if prior.fingerprint != fingerprint => Err(reused()),
            Some(_) => Err(errors::resync_required(
                "The outcome of this message is unknown; it will not be typed again",
            )),
        }
    }

    /// The start of a message the engine types into a harness's prompt, which the caller has
    /// checked under this same hold of the lock: its intent and its place in the order of the
    /// pane, with nothing written yet. No other input of the pane goes between its writes.
    pub(crate) fn begin_message(
        &mut self,
        typist: Typist,
        pane_id: &str,
        paste: &str,
        (key, fingerprint): (String, String),
    ) -> Result<Message> {
        let target = self.input_target(typist, pane_id)?;
        let operation = format!("{MESSAGE_OPERATION}{}", Uuid::new_v4());
        let bytes = STANDARD.encode(paste);
        self.begin_input(
            typist,
            pane_id,
            target,
            (key, fingerprint, operation),
            &bytes,
        )
        .map(Message)
    }
}

/// An input whose intent is recorded, ready to be written off the lock.
struct Input {
    receipt: Receipt,
    instance_id: String,
    link: Supervisor,
    carried: Carried,
    turn: Turn,
}

/// What the outcome of an input is recorded under.
struct Receipt {
    scope: String,
    key: String,
    fingerprint: String,
    actor: Value,
    operation_key: String,
}

impl Receipt {
    /// Records `result` as the outcome and replies with it. Once the supervisor accepts bytes, a
    /// failed receipt must not tell the client to send them again: the reply leaves now, the
    /// receipt is committed by the next tick, and the supervisor keeps the operation key until
    /// then.
    fn reply(self, core: &mut Core, result: Value) -> Outcome {
        core.queue_input_receipt(
            FinishedInput {
                scope: self.scope,
                key: self.key,
                fingerprint: self.fingerprint,
                result: result.clone(),
                actor: self.actor,
            },
            self.operation_key,
        );
        Outcome::Reply(result)
    }
}

impl Input {
    /// Runs `send` off the lock in the input's turn, settles what the supervisor answered and
    /// replies with what `result` makes of the number of bytes the terminal took.
    fn write(
        self,
        send: impl FnOnce(&Supervisor, &Turn, &Carried) -> Option<(Result<()>, Result<Response>)>
        + Send
        + 'static,
        result: impl FnOnce(usize) -> Value + Send + 'static,
    ) -> Outcome {
        let Self {
            receipt,
            link,
            carried,
            turn,
            ..
        } = self;
        let used = link.clone();
        Outcome::Offload(Offload::new(
            TIMED_OUT,
            supervisor_handle::DEADLINE,
            {
                let carried = carried.clone();
                move || Ok(send(&link, &turn, &carried))
            },
            move |core, sent| {
                let taken = settle(core, &used, &carried, sent)?;
                Ok(receipt.reply(core, result(taken)))
            },
        ))
    }
}

/// The bytes the terminal took of what `used` sent, settled under the lock.
fn settle(
    core: &mut Core,
    used: &Supervisor,
    carried: &Carried,
    sent: Result<Option<(Result<()>, Result<Response>)>>,
) -> Result<usize> {
    // Whatever the work did not take is sent after all, by the follow-up job. A receipt of a
    // link that was replaced is no receipt: the client is told.
    core.requeue_later(carried);
    core.settle_input(used, carried, sent?)?
        .ok_or_else(|| errors::ptyd_unavailable("Supervisor link was replaced"))
}

/// A message of `pane.view.say` whose intent is recorded.
pub(crate) struct Message(Input);

/// What a test runs off the lock just before and just after the paste of a message.
pub(crate) type Pauses = [Box<dyn FnOnce() + Send>; 2];

impl Message {
    /// Writes `paste`, whole, and then, only if `still` allows it under the Core lock, `submit`,
    /// in a second write of the same turn. `still` is told how many bytes of the paste went in.
    /// The result is `{acceptedBytes, complete}`, with `refused` when the Enter was withheld.
    pub(crate) fn type_then_submit(
        self,
        paste: Vec<u8>,
        submit: &'static str,
        [before, after]: Pauses,
        still: impl FnOnce(&mut Core, usize) -> Result<()> + Send + 'static,
    ) -> Outcome {
        let Input {
            receipt,
            instance_id,
            link,
            carried,
            turn,
        } = self.0;
        let write = Write {
            instance_id,
            message: paste,
            operation_key: receipt.operation_key.clone(),
            fingerprint: receipt.fingerprint.clone(),
        };
        let used = link.clone();
        Outcome::Offload(Offload::new(
            TIMED_OUT,
            supervisor_handle::DEADLINE,
            {
                let carried = carried.clone();
                move || {
                    before();
                    let sent = write.send(&link, &turn, &carried);
                    after();
                    Ok((sent, write, turn))
                }
            },
            move |core, done| {
                let (sent, write, turn) = match done {
                    Ok((sent, write, turn)) => (Ok(sent), write, turn),
                    Err(error) => {
                        core.requeue_later(&carried);
                        return Err(error);
                    }
                };
                let pasted = settle(core, &used, &carried, sent)?;
                let whole = pasted == write.message.len();
                let allowed = still(core, pasted);
                let mut result = json!({"acceptedBytes":pasted,"complete":false});
                match allowed {
                    // A part of a message gets no Enter, whatever else is true.
                    _ if !whole => Ok(receipt.reply(core, result)),
                    Ok(()) => Ok(Outcome::Offload(submit_message(
                        (used, carried, turn),
                        write,
                        submit,
                        receipt,
                    ))),
                    Err(error) => {
                        result["refused"] = crate::model::to_value(&errors::kind(&error))?;
                        Ok(receipt.reply(core, result))
                    }
                }
            },
        ))
    }
}

/// The second write of a message: its Enter, in the turn that pasted it.
fn submit_message(
    (link, carried, turn): (Supervisor, Carried, Turn),
    write: Write,
    submit: &'static str,
    receipt: Receipt,
) -> Offload {
    let used = link.clone();
    let pasted = write.message.len();
    Offload::new(
        TIMED_OUT,
        supervisor_handle::DEADLINE,
        move || {
            let sent = write.submit(&link, submit.as_bytes());
            Ok((sent, turn))
        },
        move |core, done| {
            // The turn ends with this step, after the Enter.
            let (sent, _turn) = done?;
            let taken = settle(core, &used, &carried, Ok(Some((Ok(()), sent))))?;
            let result = json!({
                "acceptedBytes": pasted + taken,
                "complete": taken == submit.len(),
            });
            Ok(receipt.reply(core, result))
        },
    )
}

/// What a key that comes with other content is answered with.
fn reused() -> errors::Error {
    errors::idempotency_conflict("Input key reused with different content")
}

/// A message on its way to a process, off the Core lock.
struct Write {
    instance_id: String,
    message: Vec<u8>,
    operation_key: String,
    fingerprint: String,
}

impl Write {
    fn request(&self, operation_key: String, from: usize) -> Request {
        Request::Input {
            instance_id: self.instance_id.clone(),
            bytes: STANDARD.encode(&self.message[from..]),
            operation_key,
            fingerprint: self.fingerprint.clone(),
        }
    }

    /// Writes the message in the input's turn, and gives what the terminal took in all as the
    /// receipt of one input.
    fn send(
        &self,
        link: &Supervisor,
        turn: &Turn,
        carried: &Carried,
    ) -> Option<(Result<()>, Result<Response>)> {
        let started = Instant::now();
        let first = self.request(self.operation_key.clone(), 0);
        let (earlier, receipt) = link.send_input(turn, carried, first)?;
        Some((earlier, self.rest(link, started, receipt)))
    }

    /// Writes the Enter that submits the pasted message, an operation of its own.
    fn submit(&self, link: &Supervisor, submit: &[u8]) -> Result<Response> {
        let enter = Self {
            instance_id: self.instance_id.clone(),
            message: submit.to_vec(),
            operation_key: format!("{}.enter", self.operation_key),
            fingerprint: self.fingerprint.clone(),
        };
        let started = Instant::now();
        let receipt = link.call(enter.request(enter.operation_key.clone(), 0));
        if receipt.is_ok() {
            confirm(link, enter.operation_key.clone());
        }
        enter.rest(link, started, receipt)
    }

    /// Writes again and again from where the terminal stopped after its first answer `receipt`,
    /// with the waits of a client's own retries (x-clientPolicy `terminal`). The writes after the
    /// first are operations of their own, which are confirmed at once: a message is never
    /// replayed.
    fn rest(
        &self,
        link: &Supervisor,
        started: Instant,
        mut receipt: Result<Response>,
    ) -> Result<Response> {
        let mut taken = 0;
        let mut writes = 0;
        let mut waited = 0;
        let mut wait = TERMINAL_INPUT_RETRY_DELAY_MS;
        loop {
            let Ok(Response::Accepted { bytes }) = receipt else {
                return receipt;
            };
            taken += bytes;
            if bytes > 0 {
                waited = 0;
                wait = TERMINAL_INPUT_RETRY_DELAY_MS;
            }
            let stalled = bytes == 0 && waited >= TERMINAL_INPUT_STALL_MS;
            if taken >= self.message.len() || stalled || started.elapsed() > WRITE_BUDGET {
                return Ok(Response::Accepted { bytes: taken });
            }
            if bytes == 0 {
                std::thread::sleep(Duration::from_millis(wait));
                waited += wait;
                wait = (wait * 2).min(TERMINAL_INPUT_RETRY_CEILING_MS);
            }
            writes += 1;
            let operation_key = format!("{}.{writes}", self.operation_key);
            receipt = link.call(self.request(operation_key.clone(), taken));
            if receipt.is_ok() {
                confirm(link, operation_key);
            }
        }
    }
}

/// Tells the supervisor it may forget the operation `operation_key` of a message.
fn confirm(link: &Supervisor, operation_key: String) {
    errors::log_if_failed(
        "engine.view_say_confirm_failed",
        link.call(Request::ConfirmInput { operation_key }).map(drop),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ports::{
        call_supervisor,
        testing::{FakeSupervisor, MemoryStore},
    };
    use soyeht_protocol::ErrorKind;
    use soyeht_ptyd::wire::Response;
    use std::collections::VecDeque;

    fn intent(supervisor: &str, instance: &str, operation_key: &str) -> InputIntent {
        InputIntent {
            fingerprint: "fingerprint".into(),
            operation_key: operation_key.into(),
            supervisor_id: supervisor.into(),
            instance_id: instance.into(),
        }
    }

    #[test]
    fn input_rule_reserves_once_and_rejects_ambiguous_replacement() {
        let mut store = MemoryStore::default();
        let mut waiting = Vec::new();
        let (first, _) = resolve_intent(
            &mut store,
            &mut waiting,
            ("client", "key"),
            intent("supervisor-1", "instance-1", "operation-1"),
        )
        .unwrap();
        assert_eq!(first, "operation-1");
        let (repeated, _) = resolve_intent(
            &mut store,
            &mut waiting,
            ("client", "key"),
            intent("supervisor-1", "instance-1", "unused"),
        )
        .unwrap();
        assert_eq!(repeated, first);

        let error = resolve_intent(
            &mut store,
            &mut waiting,
            ("client", "key"),
            intent("supervisor-2", "instance-2", "unused"),
        )
        .unwrap_err();
        assert_eq!(errors::kind(&error), ErrorKind::ResyncRequired);
        // Only the first wrote: a retry finds the intent and records nothing.
        assert_eq!(store.input_writes, [(0, true)]);

        let mut supervisor = FakeSupervisor {
            responses: VecDeque::from([Ok(Response::Accepted { bytes: 4 })]),
            ..FakeSupervisor::default()
        };
        let response = call_supervisor(
            &mut supervisor,
            Request::Input {
                instance_id: "instance-1".into(),
                bytes: "SAFE".into(),
                operation_key: first,
                fingerprint: "fingerprint".into(),
            },
        )
        .unwrap();
        assert!(matches!(response, Response::Accepted { bytes: 4 }));
        assert_eq!(supervisor.requests.len(), 1);
    }

    #[test]
    fn the_outcomes_that_wait_are_recorded_with_the_intent_of_the_next_input() {
        let mut store = MemoryStore::default();
        let mut waiting = vec![
            Waiting::for_test("a", "op-a", 0),
            Waiting::for_test("b", "op-b", 0),
        ];

        let (_, recorded) = resolve_intent(
            &mut store,
            &mut waiting,
            ("client", "c"),
            intent("supervisor", "instance", "op-c"),
        )
        .unwrap();

        // One write for the two outcomes and the new intent, and the supervisor may now forget
        // the operations whose outcome it carried.
        assert_eq!(store.input_writes, [(2, true)]);
        assert_eq!(recorded, ["op-a", "op-b"]);
        assert!(waiting.is_empty());

        // A retry of an input that is still waiting for its outcome finds its intent: no write,
        // and the outcomes that wait stay.
        let mut waiting = vec![Waiting::for_test("d", "op-d", 0)];
        let (found, recorded) = resolve_intent(
            &mut store,
            &mut waiting,
            ("client", "c"),
            intent("supervisor", "instance", "unused"),
        )
        .unwrap();
        assert_eq!(found, "op-c");
        assert!(recorded.is_empty());
        assert_eq!(waiting.len(), 1);
        assert_eq!(store.input_writes.len(), 1);
    }
}
