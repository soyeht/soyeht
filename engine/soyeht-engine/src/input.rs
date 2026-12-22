use crate::{
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
    input_receipts::{Waiting, operation_keys},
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
        self.pane_input_then(connection, params, |_, _| {})
    }

    /// `pane.input`, telling `typed` how many bytes the terminal took once it did.
    pub(crate) fn pane_input_then(
        &mut self,
        connection: &str,
        params: &Value,
        typed: impl FnOnce(&mut Core, usize) + Send + 'static,
    ) -> Result<Outcome> {
        let id = errors::param_str(params, "paneId")?;
        let target = self.input_target(connection, id)?;
        let scope = self.clients[connection].scope.clone();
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
        let input = self.begin_input(connection, id, target, (key, fingerprint), &bytes)?;
        let request = Request::Input {
            instance_id: input.instance_id.clone(),
            bytes,
            operation_key: input.operation_key.clone(),
            fingerprint: input.fingerprint.clone(),
        };
        Ok(input.write(
            move |link, turn, carried| link.send_input(turn, carried, request),
            move |core, taken| {
                typed(core, taken);
                json!({"acceptedBytes":taken})
            },
        ))
    }

    /// What goes before any write of an input, under the lock that checked it: its durable
    /// intent, the end of the question it may answer, and its place in the order of its process.
    fn begin_input(
        &mut self,
        connection: &str,
        pane_id: &str,
        (instance_id, supervisor_id): (String, String),
        (key, fingerprint): (String, String),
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
                operation_key: Uuid::new_v4().to_string(),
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
            scope,
            key,
            fingerprint,
            actor,
            instance_id,
            operation_key,
            link,
            carried,
            turn,
        })
    }

    /// The process an input to the pane `id` goes to, and its supervisor: an open terminal pane
    /// that no move holds. Typing ends the size another device holds of the pane.
    fn input_target(&mut self, connection: &str, id: &str) -> Result<(String, String)> {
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
        crate::pane_size::computer_acted(self, connection, id);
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

    /// Types the whole of `message` into the pane, for a request the caller has checked under
    /// this same hold of the lock, with its key and fingerprint. The terminal takes a long
    /// message in several writes, so the engine writes until it has all of it or the terminal
    /// takes nothing for a while, and no other input of the pane goes between them.
    pub(crate) fn type_whole(
        &mut self,
        connection: &str,
        pane_id: &str,
        message: Vec<u8>,
        key: String,
        fingerprint: String,
    ) -> Result<Outcome> {
        let target = self.input_target(connection, pane_id)?;
        let bytes = STANDARD.encode(&message);
        let input = self.begin_input(connection, pane_id, target, (key, fingerprint), &bytes)?;
        let length = message.len();
        let write = Write {
            instance_id: input.instance_id.clone(),
            message,
            operation_key: input.operation_key.clone(),
            fingerprint: input.fingerprint.clone(),
        };
        Ok(input.write(
            move |link, turn, carried| write.send(link, turn, carried),
            move |_, taken| json!({"acceptedBytes":taken,"complete":taken == length}),
        ))
    }
}

/// An input whose intent is recorded, ready to be written off the lock.
struct Input {
    scope: String,
    key: String,
    fingerprint: String,
    actor: Value,
    instance_id: String,
    operation_key: String,
    link: Supervisor,
    carried: Carried,
    turn: Turn,
}

impl Input {
    /// Runs `send` off the lock in the input's turn, settles what the supervisor answered and
    /// replies with what `result` makes of the number of bytes the terminal took.
    fn write(
        self,
        send: impl FnOnce(&Supervisor, &Turn, &Carried) -> Option<(Result<()>, Result<Response>)>
        + Send
        + 'static,
        result: impl FnOnce(&mut Core, usize) -> Value + Send + 'static,
    ) -> Outcome {
        let Self {
            scope,
            key,
            fingerprint,
            actor,
            operation_key,
            link,
            carried,
            turn,
            ..
        } = self;
        let used = link.clone();
        Outcome::Offload(Offload::new(
            "Supervisor input timed out",
            supervisor_handle::DEADLINE,
            {
                let carried = carried.clone();
                move || Ok(send(&link, &turn, &carried))
            },
            move |core, sent| {
                // Whatever the work did not take is sent after all, by the follow-up job. A
                // receipt of a link that was replaced is no receipt: the client is told.
                core.requeue_later(&carried);
                let sent = sent?;
                let taken = core
                    .settle_input(&used, &carried, sent)?
                    .ok_or_else(|| errors::ptyd_unavailable("Supervisor link was replaced"))?;
                let result = result(core, taken);
                // Once the supervisor accepts bytes, a failed receipt must not tell the client to
                // send them again. The reply leaves now; the receipt is committed by the next
                // tick, and the supervisor keeps the operation key until then.
                core.queue_input_receipt(
                    FinishedInput {
                        scope,
                        key,
                        fingerprint,
                        result: result.clone(),
                        actor,
                    },
                    operation_key,
                );
                Ok(Outcome::Reply(result))
            },
        ))
    }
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

    /// Writes the message, again and again from where the terminal stopped, with the waits of a
    /// client's own retries (x-clientPolicy `terminal`), and gives what it took in all as the
    /// receipt of one input. The writes after the first are operations of their own, which are
    /// confirmed at once: a message is never replayed.
    fn send(
        &self,
        link: &Supervisor,
        turn: &Turn,
        carried: &Carried,
    ) -> Option<(Result<()>, Result<Response>)> {
        let started = Instant::now();
        let first = self.request(self.operation_key.clone(), 0);
        let (earlier, mut receipt) = link.send_input(turn, carried, first)?;
        let mut taken = 0;
        let mut writes = 0;
        let mut waited = 0;
        let mut wait = TERMINAL_INPUT_RETRY_DELAY_MS;
        loop {
            let Ok(Response::Accepted { bytes }) = receipt else {
                return Some((earlier, receipt));
            };
            taken += bytes;
            if bytes > 0 {
                waited = 0;
                wait = TERMINAL_INPUT_RETRY_DELAY_MS;
            }
            let stalled = bytes == 0 && waited >= TERMINAL_INPUT_STALL_MS;
            if taken >= self.message.len() || stalled || started.elapsed() > WRITE_BUDGET {
                return Some((earlier, Ok(Response::Accepted { bytes: taken })));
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
                errors::log_if_failed(
                    "engine.view_say_confirm_failed",
                    link.call(Request::ConfirmInput { operation_key }).map(drop),
                );
            }
        }
    }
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
