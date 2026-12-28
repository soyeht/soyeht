use crate::{
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
    input_receipts::{Waiting, operation_keys},
    offload::Offload,
    ports::StorePort,
    supervisor_handle::{self, Carried, FollowUps, Supervisor, Turn},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use soyeht_platform::log;
use soyeht_protocol::{
    ErrorKind, PaneViewSayResult,
    client_policy::{
        RENDERED_INPUT_PASTE_END, RENDERED_INPUT_PASTE_START, TERMINAL_INPUT_RETRY_CEILING_MS,
        TERMINAL_INPUT_RETRY_DELAY_MS, TERMINAL_INPUT_STALL_MS,
    },
    method::PANE_INPUT,
};
use soyeht_ptyd::wire::{Request, Response};
use soyeht_store::{
    database::MESSAGE_OPERATION,
    domain::{FinishedInput, InputIntent},
};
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

impl Core {
    /// `pane.input`: the durable intent is recorded under the lock, the bytes go to the
    /// supervisor with no lock, and the receipt is made durable under it (ADR 0117). The
    /// connection answers its next request only after this one, so inputs keep their order.
    pub fn pane_input(&mut self, connection: &str, params: &Value) -> Result<Outcome> {
        let id = errors::param_str(params, "paneId")?;
        let scope = self.clients[connection].scope.clone();
        let key = errors::param_str(params, "idempotencyKey")?.to_owned();
        let fingerprint = STANDARD.encode(crate::auth::token_hash(
            &json!([PANE_INPUT, params]).to_string(),
        ));
        let bytes = errors::param_str(params, "bytes")?.to_owned();
        // A retry that reaches the engine before the receipt is durable gets the queued outcome
        // without checking pane state or counting as typing.
        if let Some(waiting) = self.queued_input_outcome(&scope, &key) {
            if waiting.fingerprint != fingerprint {
                return Err(reused());
            }
            return Ok(Outcome::Reply(waiting.result.clone()));
        }
        let target = self.input_target(Some(connection), id)?;
        let operation = Uuid::new_v4().to_string();
        let input = self.begin_input(
            connection,
            id,
            target,
            (key, fingerprint, operation),
            &bytes,
        )?;
        crate::rendered_view::person_typed(self, id, &bytes);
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
        connection: &str,
        pane_id: &str,
        (instance_id, supervisor_id): (String, String),
        (key, fingerprint, operation_key): (String, String, String),
        bytes: &str,
    ) -> Result<Input> {
        let scope = self.clients[connection].scope.clone();
        let actor = self.actor_json(connection)?;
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
                client: Some((scope, key, actor)),
                fingerprint,
                operation_key,
            },
            instance_id,
            link,
            carried,
            turn,
        })
    }

    /// The process an input to the pane `id` goes to, and its supervisor: an open terminal pane
    /// that no move holds. Typing ends the size another device holds of the pane.
    fn input_target(&mut self, connection: Option<&str>, id: &str) -> Result<(String, String)> {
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
        if let Some(connection) = connection {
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
        connection: &str,
        key: &str,
        fingerprint: &str,
    ) -> Result<Option<Value>> {
        let scope = &self.clients[connection].scope;
        if let Some(waiting) = self.queued_input_outcome(scope, key) {
            return (waiting.fingerprint == fingerprint)
                .then(|| Some(waiting.result.clone()))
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

    /// The start of the message `pane.view.say` types, for a request the caller has checked under
    /// this same hold of the lock: its intent and its place in the order of the pane, with
    /// nothing written yet. No other input of the pane goes between its writes.
    pub(crate) fn begin_message(
        &mut self,
        connection: &str,
        pane_id: &str,
        paste: &str,
        (key, fingerprint): (String, String),
    ) -> Result<Message> {
        let target = self.input_target(Some(connection), pane_id)?;
        let operation = format!("{MESSAGE_OPERATION}{}", Uuid::new_v4());
        let bytes = STANDARD.encode(paste);
        self.begin_input(
            connection,
            pane_id,
            target,
            (key, fingerprint, operation),
            &bytes,
        )
        .map(Message)
    }

    /// The start of a stored terminal message, checked under this same hold of the lock: `record`
    /// commits its `typing` state with the new operation key before any byte is written, and the
    /// message takes its turn on the pane.
    pub(crate) fn begin_stored_message(
        &mut self,
        pane_id: &str,
        paste: &str,
        record: impl FnOnce(&mut Core, &str) -> Result<bool>,
    ) -> Result<Option<Message>> {
        let (instance_id, _) = self.input_target(None, pane_id)?;
        let link = self.supervisor()?;
        let operation_key = format!("{MESSAGE_OPERATION}{}", Uuid::new_v4());
        if !record(self, &operation_key)? {
            return Ok(None);
        }
        let bytes = STANDARD.encode(paste);
        let fingerprint = STANDARD.encode(crate::auth::token_hash(paste));
        crate::rendered_view::input_sent(self, pane_id, &bytes);
        let carried = self.take_later_for(&instance_id);
        let turn = self.turn(&[&instance_id]);
        Ok(Some(Message(Input {
            receipt: Receipt {
                client: None,
                fingerprint,
                operation_key,
            },
            instance_id,
            link,
            carried,
            turn,
        })))
    }
}

/// What a write off the lock brings back: the follow-up sends it carried and the supervisor's
/// answer, or nothing when it came too late for its turn.
type Sent = Option<(FollowUps, Result<Response>)>;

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
    /// Client receipt (`scope`, `key`, `actor`); `None` for a stored terminal message.
    client: Option<(String, String, Value)>,
    fingerprint: String,
    operation_key: String,
}

impl Receipt {
    /// Records `result` as the outcome and replies with it. Once the supervisor accepts bytes, a
    /// failed receipt must not tell the client to send them again: the reply leaves now, the
    /// receipt is committed by the next tick, and the supervisor keeps the operation key until
    /// then.
    fn reply(self, core: &mut Core, result: Value) -> Outcome {
        match self.client {
            Some((scope, key, actor)) => core.queue_input_receipt(
                FinishedInput {
                    scope,
                    key,
                    fingerprint: self.fingerprint,
                    result: result.clone(),
                    actor,
                },
                self.operation_key,
            ),
            None => core.send_later(Request::ConfirmInput {
                operation_key: self.operation_key,
            }),
        }
        Outcome::Reply(result)
    }
}

impl Input {
    /// Runs `send` off the lock in the input's turn, settles what the supervisor answered and
    /// replies with what `result` makes of the number of bytes the terminal took.
    fn write(
        self,
        send: impl FnOnce(&Supervisor, &Turn, &Carried) -> Sent + Send + 'static,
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
    sent: Result<Sent>,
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
    /// Writes `paste`, whole, and hands the message to `check`, which has its Enter written, in a
    /// second write of the same turn, or withholds it. `reached` is told first whether any byte of
    /// the paste may have reached the terminal. The result is `{acceptedBytes, complete}`, with
    /// `refused` when the Enter was withheld.
    pub(crate) fn type_then_check(
        self,
        paste: Vec<u8>,
        submit: &'static str,
        [before, after]: Pauses,
        reached: impl FnOnce(&mut Core, bool) -> Result<()> + Send + 'static,
        check: impl FnOnce(&mut Core, Pasted) -> Result<Outcome> + Send + 'static,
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
                let ((sent, taken), write, turn) = match done {
                    Ok(done) => done,
                    Err(error) => {
                        // Sends the work had not taken are never made: nothing was written.
                        let none = core.requeue_later(&carried);
                        reached(core, !none)?;
                        return Err(error);
                    }
                };
                let pasted = match settle(core, &used, &carried, Ok(sent)) {
                    Ok(pasted) => pasted,
                    Err(error) => {
                        // A write the supervisor refused, none taken before it, wrote nothing.
                        reached(core, taken > 0 || !refused(&error))?;
                        return Err(error);
                    }
                };
                reached(core, pasted > 0)?;
                // A part of a message gets no Enter, whatever else is true.
                if pasted < write.message.len() {
                    return Ok(receipt.reply(core, said(pasted, false, None)?));
                }
                let message = Pasted {
                    link: used,
                    carried,
                    turn,
                    write,
                    submit,
                    receipt,
                };
                check(core, message)
            },
        ))
    }
}

/// A message whose paste went in whole, holding its turn: its Enter is still to be written or
/// withheld, so no other input of the pane goes between the two.
pub(crate) struct Pasted {
    link: Supervisor,
    carried: Carried,
    turn: Turn,
    write: Write,
    submit: &'static str,
    receipt: Receipt,
}

impl Pasted {
    /// Writes the Enter, and runs `sent` once the terminal took it whole.
    pub(crate) fn submit(self, sent: impl FnOnce(&mut Core) + Send + 'static) -> Outcome {
        Outcome::Offload(submit_message(
            (self.link, self.carried, self.turn),
            self.write,
            self.submit,
            self.receipt,
            sent,
        ))
    }

    /// Ends the message with no Enter, and says `why`.
    pub(crate) fn withhold(self, core: &mut Core, why: &errors::Error) -> Result<Outcome> {
        let result = said(self.write.message.len(), false, Some(errors::kind(why)))?;
        Ok(self.receipt.reply(core, result))
    }
}

/// Whether the supervisor answered and refused the write, which then wrote nothing.
fn refused(error: &errors::Error) -> bool {
    matches!(
        error,
        errors::Error::Supervisor(soyeht_ptyd::Error::Remote { .. })
    )
}

/// The result of `pane.view.say`: the bytes the terminal took, whether they are the whole message
/// and its Enter, and why the Enter was withheld.
fn said(accepted: usize, complete: bool, refused: Option<ErrorKind>) -> Result<Value> {
    crate::model::to_value(&PaneViewSayResult {
        accepted_bytes: u32::try_from(accepted).unwrap_or(u32::MAX),
        complete,
        refused,
    })
}

/// The second write of a message: its Enter, in the turn that pasted it.
fn submit_message(
    (link, carried, turn): (Supervisor, Carried, Turn),
    write: Write,
    submit: &'static str,
    receipt: Receipt,
    entered: impl FnOnce(&mut Core) + Send + 'static,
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
            let taken = settle(core, &used, &carried, Ok(Some((FollowUps::none(), sent))))?;
            if taken == submit.len() {
                entered(core);
            }
            let result = said(pasted + taken, taken == submit.len(), None)?;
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
    /// receipt of one input, with the bytes taken even when a later write failed. A paste marker
    /// the terminal took a part of, and a paste it left open, are closed.
    fn send(&self, link: &Supervisor, turn: &Turn, carried: &Carried) -> (Sent, usize) {
        let started = Instant::now();
        let first = self.request(self.operation_key.clone(), 0);
        let Some((earlier, receipt)) = link.send_input(turn, carried, first) else {
            return (None, 0);
        };
        let (receipt, taken) = self.rest(link, started, receipt);
        self.close(link, taken);
        (Some((earlier, receipt)), taken)
    }

    /// Writes the Enter that submits the pasted message, once: a terminal with no room for it
    /// gets none, because a later try would come after the last check.
    fn submit(&self, link: &Supervisor, submit: &[u8]) -> Result<Response> {
        self.then(link, "enter", submit).1
    }

    /// The bytes of the paste markers that a message of which the terminal took `taken` bytes
    /// still needs, which press no key: the rest of a marker that was cut, and the end of a paste
    /// that was opened.
    fn missing(&self, taken: usize) -> Vec<u8> {
        let start = RENDERED_INPUT_PASTE_START.len();
        let end = self
            .message
            .len()
            .saturating_sub(RENDERED_INPUT_PASTE_END.len());
        if taken == 0 {
            Vec::new()
        } else if taken > end {
            self.message.get(taken..).unwrap_or_default().to_vec()
        } else {
            let opening = self.message.get(taken..start).unwrap_or_default();
            [opening, RENDERED_INPUT_PASTE_END.as_bytes()].concat()
        }
    }

    /// Writes [`Write::missing`] once, at once, so that what the person types next is not taken as
    /// pasted text. A terminal that takes none or a part of it keeps the paste open, which is
    /// logged: a later try could reach a program that reads after this one.
    fn close(&self, link: &Supervisor, taken: usize) {
        let missing = self.missing(taken);
        if missing.is_empty() {
            return;
        }
        const LEFT_OPEN: &str = "engine.view_say_paste_left_open";
        match self.then(link, "end", &missing).1 {
            Ok(Response::Accepted { bytes }) if bytes == missing.len() => {}
            Ok(_) => log::event(LEFT_OPEN, &[]),
            Err(error) => log::failure(LEFT_OPEN, &error),
        }
    }

    /// Writes `bytes` once as an operation of its own beside the message's, `name` apart.
    fn then(&self, link: &Supervisor, name: &str, bytes: &[u8]) -> (Self, Result<Response>) {
        let next = Self {
            instance_id: self.instance_id.clone(),
            message: bytes.to_vec(),
            operation_key: format!("{}.{name}", self.operation_key),
            fingerprint: self.fingerprint.clone(),
        };
        let receipt = link.call(next.request(next.operation_key.clone(), 0));
        if receipt.is_ok() {
            confirm(link, next.operation_key.clone());
        }
        (next, receipt)
    }

    /// Writes again and again from where the terminal stopped after its first answer `receipt`,
    /// with the waits of a client's own retries (x-clientPolicy `terminal`), and gives the answer
    /// of the whole with the bytes taken. The writes after the first are operations of their own,
    /// which are confirmed at once: a message is never replayed.
    fn rest(
        &self,
        link: &Supervisor,
        started: Instant,
        mut receipt: Result<Response>,
    ) -> (Result<Response>, usize) {
        let mut taken = 0;
        let mut writes = 0;
        let mut waited = 0;
        let mut wait = TERMINAL_INPUT_RETRY_DELAY_MS;
        loop {
            let Ok(Response::Accepted { bytes }) = receipt else {
                return (receipt, taken);
            };
            taken += bytes;
            if bytes > 0 {
                waited = 0;
                wait = TERMINAL_INPUT_RETRY_DELAY_MS;
            }
            let stalled = bytes == 0 && waited >= TERMINAL_INPUT_STALL_MS;
            if taken >= self.message.len() || stalled || started.elapsed() > WRITE_BUDGET {
                return (Ok(Response::Accepted { bytes: taken }), taken);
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
mod retry_tests;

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
