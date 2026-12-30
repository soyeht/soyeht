//! Durable per-pane task loop.

use super::{api::parameters, new_loop_config};
use crate::{
    agents::{
        Changes,
        state::{Phase, State},
        transcript,
    },
    core::Core,
    errors::{self, Result},
    ports::StorePort,
};
use serde_json::{Value, json};
use soyeht_protocol::{
    LoopConfig, LoopSetParams, LoopStopWhen, PaneState, PromptOrigin, Role, TranscriptKind,
    TranscriptMessage, TranscriptRole, event, method,
};
use soyeht_store::database::Change;
use uuid::Uuid;

const LOOP_PROMPT_PREFIX: &str = "loop:";
/// Rounds with nothing to do, one after the other, that end a loop.
const EMPTY_ROUNDS: u32 = 3;

#[derive(Clone)]
pub(crate) struct TaskLoopChange {
    pane_id: String,
    config: LoopConfig,
    next_tick_ms: u64,
}

impl TaskLoopChange {
    pub(crate) fn persist(&self, change: &Change<'_>) -> soyeht_store::Result<()> {
        change.save_loop_config(&self.pane_id, &self.config, self.next_tick_ms)
    }

    pub(super) fn ended(&self) -> (String, Value) {
        three_empty(&self.pane_id)
    }
}

#[derive(Clone)]
pub(crate) struct TaskNextLoop {
    pane_id: String,
    config: LoopConfig,
    next_tick_ms: u64,
    on_empty_stop: Option<(u32, State, TranscriptMessage)>,
}

impl TaskNextLoop {
    pub(super) fn stopped_state(&self) -> Option<State> {
        self.on_empty_stop
            .as_ref()
            .map(|(_, state, _)| state.clone())
    }
}

fn stopped_message(state: &mut State, generation: u32, text: String) -> Result<TranscriptMessage> {
    transcript::new_message(
        state,
        generation,
        TranscriptRole::System,
        TranscriptKind::System,
        text,
        true,
    )
}

pub(super) fn put_stopped_notice(
    pane: &str,
    state: &mut State,
    generation: u32,
    text: String,
    changes: &mut Changes,
) -> Result<()> {
    let notice = stopped_message(state, generation, text)?;
    transcript::put(changes, pane, notice, "system_message")
}

pub(crate) fn record_task_next(
    change: &Change<'_>,
    context: Option<&TaskNextLoop>,
    empty: bool,
) -> soyeht_store::Result<Vec<(String, Value)>> {
    let Some(context) = context else {
        return Ok(Vec::new());
    };
    let mut config = context.config.clone();
    config.empty_results = Some(if empty {
        config.empty_results.unwrap_or(0).saturating_add(1)
    } else {
        0
    });
    let stopped = empty
        && config.stop_when == LoopStopWhen::ThreeEmpty
        && config.empty_results.unwrap_or(0) >= EMPTY_ROUNDS;
    if stopped {
        config.enabled = false;
    }
    change.save_loop_config(&context.pane_id, &config, context.next_tick_ms)?;
    let mut events = Vec::new();
    if stopped {
        if let Some((generation, state, notice)) = &context.on_empty_stop {
            soyeht_store::agents::save_runtime(change, &context.pane_id, *generation, state)?;
            soyeht_store::agents::save_message(change, &context.pane_id, notice)?;
            events.push((
                event::PANE_UPDATE.into(),
                transcript::event(&context.pane_id, notice, "system_message"),
            ));
        }
        events.push(three_empty(&context.pane_id));
    }
    Ok(events)
}

fn three_empty(pane: &str) -> (String, Value) {
    (
        event::LOOP_STOPPED.into(),
        json!({"paneId":pane,"reason":"three_empty"}),
    )
}

pub(crate) fn explicit_off(pane: &str) -> (String, Value) {
    (
        event::LOOP_STOPPED.into(),
        json!({"paneId":pane,"reason":"explicit_off"}),
    )
}

/// The end of the loop of `pane`, once it lost `lost` tasks one after the other because it could not
/// start for them: rounds that did nothing. Whatever the loop stops for, one with no limit of rounds
/// would otherwise take the task and lose it for ever.
pub(super) fn end_after_lost_tasks(
    core: &Core,
    pane: &str,
    lost: u32,
) -> Result<Option<TaskLoopChange>> {
    if lost < EMPTY_ROUNDS {
        return Ok(None);
    }
    turned_off(core, pane)
}

/// The change that turns off the loop of `pane`, when one is on.
pub(crate) fn turned_off(core: &Core, pane: &str) -> Result<Option<TaskLoopChange>> {
    let saved = core.store.loop_config(pane).map_err(errors::storage)?;
    Ok(saved
        .filter(|(config, _)| config.enabled)
        .map(|(mut config, next_tick_ms)| {
            config.enabled = false;
            TaskLoopChange {
                pane_id: pane.into(),
                config,
                next_tick_ms,
            }
        }))
}

impl Core {
    pub(crate) fn loop_set(&mut self, connection: &str, raw: &Value) -> Result<Value> {
        let params: LoopSetParams = parameters(raw)?;
        let actor = self.task_actor(connection)?;
        if matches!(actor.role, Role::Agent | Role::Chief)
            && actor.pane_id.as_deref() != Some(params.pane_id.as_str())
        {
            return Err(errors::forbidden_role(
                "An agent may configure only its own loop",
            ));
        }
        self.agent_state(&params.pane_id)?;
        let config = new_loop_config(&params)?;
        let next_tick_ms = next_tick(self.now_ms(), config.interval)?;
        let pane_id = params.pane_id.clone();
        let stopped = !config.enabled;
        let mutation = self.mutate(connection, method::LOOP_SET, raw, move |change| {
            change.save_loop_config(&pane_id, &config, next_tick_ms)?;
            let events = if stopped {
                vec![explicit_off(&pane_id)]
            } else {
                Vec::new()
            };
            Ok((json!({"config":config}), events))
        })?;
        let retries = &mut self.supervisor_retry.dispatch_retries;
        retries.forget_lost_tasks(&params.pane_id);
        Ok(mutation.result)
    }

    pub(crate) fn advance_task_loops(&mut self) -> Result<()> {
        let now = self.now_ms().max(0) as u64;
        let due = self.store.due_loop_configs(now).map_err(errors::storage)?;
        for (pane, config, _) in due {
            let advanced = self.advance_task_loop(&pane, &config, now);
            let key = format!("task_loop:{pane}");
            if advanced.is_err() {
                // Held back by one interval, so the row neither spins the poll nor, by a fixed
                // past tick, sorts ahead of the others on every later tick.
                let held = self.hold_task_loop(&pane, now);
                self.background
                    .report(&format!("task_loop_hold:{pane}"), &held);
            }
            self.background.report(&key, &advanced);
        }
        Ok(())
    }

    fn advance_task_loop(&mut self, pane: &str, config: &LoopConfig, now: u64) -> Result<()> {
        if self.loop_can_dispatch(pane, now)? {
            self.dispatch_loop_prompt(pane, config.clone(), now)?;
        }
        Ok(())
    }

    /// Moves the next tick of the loop of `pane` one interval ahead and changes nothing else.
    /// The configuration is read again: the failure may have come after a round was
    /// committed, and that round, or the end of the loop, must stay.
    fn hold_task_loop(&mut self, pane: &str, now: u64) -> Result<()> {
        let Some((config, _)) = self.store.loop_config(pane).map_err(errors::storage)? else {
            return Ok(());
        };
        if !config.enabled {
            return Ok(());
        }
        let next_tick_ms = next_tick(now as i64, config.interval)?;
        StorePort::mutate(
            &mut self.store,
            "engine",
            &Uuid::new_v4().to_string(),
            "task-loop-hold",
            |change| {
                change.save_loop_config(pane, &config, next_tick_ms)?;
                Ok((json!({}), Vec::new()))
            },
        )
        .map_err(errors::storage)?;
        Ok(())
    }

    pub(crate) fn task_next_loop(&self, pane: &str) -> Result<Option<TaskNextLoop>> {
        let mut state = self.agent_state(pane)?;
        if !state
            .active
            .as_ref()
            .is_some_and(|prompt| prompt.prompt_id.starts_with(LOOP_PROMPT_PREFIX))
        {
            return Ok(None);
        }
        let Some((config, next_tick_ms)) = self.store.loop_config(pane).map_err(errors::storage)?
        else {
            return Ok(None);
        };
        if !config.enabled {
            return Ok(None);
        }
        let stops_if_empty = config.stop_when == LoopStopWhen::ThreeEmpty
            && config.empty_results.unwrap_or(0).saturating_add(1) >= EMPTY_ROUNDS;
        let on_empty_stop = if stops_if_empty {
            let generation = self.pane(pane)?.stored.pane.generation;
            let notice = stopped_message(
                &mut state,
                generation,
                "The loop stopped: three rounds in a row found nothing to do.".into(),
            )?;
            Some((generation, state, notice))
        } else {
            None
        };
        Ok(Some(TaskNextLoop {
            pane_id: pane.into(),
            config,
            next_tick_ms,
            on_empty_stop,
        }))
    }

    fn loop_can_dispatch(&self, pane: &str, now: u64) -> Result<bool> {
        let Some(saved) = self.panes.get(pane).filter(|pane| !pane.stored.closed) else {
            return Ok(false);
        };
        let state = self.agent_state(pane)?;
        let no_task = self
            .store
            .active_task_for_pane(pane)
            .map_err(errors::storage)?
            .is_none();
        let no_question = self
            .store
            .agent_open_requests(pane)
            .map_err(errors::storage)?
            .is_empty();
        Ok(saved.stored.pane.state == PaneState::Idle
            && state.phase == Phase::Ready
            && state.active.is_none()
            && state.queue.is_empty()
            && !state.queue_paused
            && state.draft_until_ms <= now as i64
            && no_task
            && no_question)
    }

    fn dispatch_loop_prompt(&mut self, pane: &str, mut config: LoopConfig, now: u64) -> Result<()> {
        let round = config.rounds.unwrap_or(0).saturating_add(1);
        config.rounds = Some(round);
        let next_tick_ms = next_tick(now as i64, config.interval)?;
        let round_limit = config.max_rounds > 0 && round >= config.max_rounds;
        if round_limit {
            config.enabled = false;
        }
        let mut state = self.agent_state(pane)?;
        state.enqueue_identified(
            format!("{LOOP_PROMPT_PREFIX}{}", Uuid::new_v4()),
            config.prompt.clone(),
            PromptOrigin::Automatic,
            self.timestamp(),
        )?;
        let mut events = vec![
            crate::agents::methods::queued(pane, &state, self.now_ms(), None)?,
            (
                event::LOOP_TICK.into(),
                json!({"paneId":pane,"round":round,"of":config.max_rounds}),
            ),
        ];
        if round_limit {
            events.push((
                event::LOOP_STOPPED.into(),
                json!({"paneId":pane,"reason":"round_limit"}),
            ));
        }
        let max_rounds = config.max_rounds;
        let saved = self.pane(pane)?.stored.clone();
        let mut changes = Changes {
            events,
            task_loop: Some(TaskLoopChange {
                pane_id: pane.into(),
                config,
                next_tick_ms,
            }),
            ..Changes::default()
        };
        if round_limit {
            let text =
                format!("The loop ends with this round: it was round {round} of {max_rounds}.");
            put_stopped_notice(pane, &mut state, saved.pane.generation, text, &mut changes)?;
        }
        self.commit_agent(saved, state, changes, None, json!({}))?;
        Ok(())
    }
}

fn next_tick(now_ms: i64, interval_seconds: u32) -> Result<u64> {
    let delay = u64::from(interval_seconds)
        .checked_mul(1_000)
        .ok_or_else(|| errors::invalid("Loop interval exceeds its range"))?;
    (now_ms.max(0) as u64)
        .checked_add(delay)
        .ok_or_else(|| errors::invalid("Loop deadline exceeds its range"))
}

#[cfg(test)]
mod tests;
