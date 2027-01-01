//! The terminal path of the tick: new output of a shell pane moves from the supervisor into the
//! pane's screen, and the supervisor is told it may drop what is safe on disk.
//!
//! The tick holds the Core lock, so it never waits for the supervisor or the disk (ADR 0079,
//! ADR 0095, ADR 0117). Each pane has one background job: it asks the supervisor for the new
//! output with no lock, and the output is put into the memory of the screen under the lock when
//! the job is applied. `terminal_writes` writes it to the pane's segment file off the lock; the
//! flush of what was written runs on a background worker and the acknowledgement follows it, also
//! off the lock. The supervisor keeps the output until then, so a crash before the flush loses
//! nothing: the engine drains it again from its last durable position, and so it does for a read
//! that no longer fits the pane when it is applied. A pane whose memory is full of output the disk
//! has not taken is not read until it has: the supervisor keeps the rest.

use crate::supervisor_watch::ReadSummary;
use crate::terminal_status;
use crate::{
    core::Core,
    errors::{self, Result},
    supervisor_handle::Supervisor,
    terminal_writes,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use soyeht_platform::log;
use soyeht_protocol::PaneState;
use soyeht_ptyd::wire::{Output, Request, Response};
use soyeht_store::segments::SharedRecord;
use std::sync::Arc;

/// The background job that makes a pane's output durable and then acknowledges it.
fn flush_job(pane_id: &str) -> String {
    format!("pane.flush:{pane_id}")
}

/// The background job that reads a pane's new output from the supervisor.
fn drain_job(pane_id: &str) -> String {
    format!("pane.drain:{pane_id}")
}

/// What a drain job read from the supervisor, with no lock.
pub(crate) struct Read {
    pub(crate) output: Output,
    /// The exit status the supervisor recorded, looked up when the read reached the end of an
    /// exited process. The supervisor records it just after it marks the process exited, so a
    /// status that is not there yet stays unknown rather than guessed.
    pub(crate) exit_code: Option<i64>,
    /// The read reached the end of an exited process and the pane did not know yet. A process
    /// that is already known to be dead keeps saying so until it is closed; that is not news.
    exit_news: bool,
}

/// What a drain job brings: the read, its output decoded and what the harness of the pane reported
/// in it. The decoding and the search for reports cost the length of the output, so they are the
/// job's and not the lock's.
struct Drained {
    read: Read,
    bytes: Vec<u8>,
    reports: terminal_status::Found,
}

fn drain(
    supervisor: &Supervisor,
    instance_id: &str,
    from_seq: u64,
    look_up_exit: bool,
    search: terminal_status::Search,
) -> Result<Drained> {
    let mut read = read_output(supervisor, instance_id, from_seq, look_up_exit)?;
    let bytes = STANDARD
        .decode(std::mem::take(&mut read.output.bytes))
        .map_err(|_| errors::ptyd_unavailable("Invalid output encoding"))?;
    let reports = search.run(&read.output, &bytes, from_seq);
    Ok(Drained {
        read,
        bytes,
        reports,
    })
}

/// Where a drain job started, to tell when it is applied whether the pane is still the one it
/// read for.
struct Started {
    instance_id: String,
    sequence_base: u64,
    next: u64,
    supervisor: Supervisor,
}

/// Whether a drain found something the tick should apply at once: output, a gap, an exit the
/// pane did not know, or an error (a lost link is dropped when its error is applied).
fn has_news(drained: &Result<Drained>) -> bool {
    !drained.as_ref().is_ok_and(|Drained { read, bytes, .. }| {
        bytes.is_empty() && !read.exit_news && read.output.gap.is_none()
    })
}

pub(crate) fn read_output(
    supervisor: &Supervisor,
    instance_id: &str,
    from_seq: u64,
    look_up_exit: bool,
) -> Result<Read> {
    let Response::Output(output) = supervisor.call(Request::Drain {
        instance_id: instance_id.to_owned(),
        from_seq,
    })?
    else {
        return Err(errors::ptyd_unavailable("Invalid output response"));
    };
    let exit_news = output.exited && output.next_seq >= output.end_seq && look_up_exit;
    let exit_code = if exit_news {
        exit_code_of(supervisor, instance_id)?
    } else {
        None
    };
    Ok(Read {
        output,
        exit_code,
        exit_news,
    })
}

/// The exit status the supervisor recorded for an instance, if it has recorded one.
fn exit_code_of(supervisor: &Supervisor, instance_id: &str) -> Result<Option<i64>> {
    let Response::Instances(instances) = supervisor.call(Request::List)? else {
        return Err(errors::ptyd_unavailable("Invalid process registry"));
    };
    Ok(instances
        .iter()
        .find(|i| i.instance_id == instance_id)
        .and_then(|i| i.exit_code)
        .map(i64::from))
}

impl Core {
    /// Whether no read of the output of pane `id` is under way or waits to be applied.
    pub(crate) fn drain_idle(&self, id: &str) -> bool {
        self.background.accepts(&drain_job(id))
    }

    /// Starts reading what the supervisor holds for the shell pane `id`, unless the last read
    /// of the pane has not been applied yet. The read is applied by
    /// [`Core::finish_terminal_drain`].
    pub(crate) fn drain_terminal(&mut self, id: &str) -> Result<()> {
        let job = drain_job(id);
        if !self.background.accepts(&job) || !self.pane(id)?.screen.has_room() {
            return Ok(());
        }
        let saved = self.pane(id)?.stored.clone();
        let instance_id = errors::invariant(
            saved.instance_id.clone(),
            "Running pane has no adopted process",
        )?;
        // With the supervisor's notices a process is read when it has output, not on every tick.
        if self.watch.is_active() && !self.watch.should_read(&instance_id, self.polling_woken()) {
            return Ok(());
        }
        let next = self.pane(id)?.screen.next_offset();
        let seq = next.saturating_sub(saved.sequence_base);
        let supervisor = self.supervisor()?;
        let started = Started {
            instance_id: instance_id.clone(),
            sequence_base: saved.sequence_base,
            next,
            supervisor: supervisor.clone(),
        };
        let look_up_exit = saved.pane.state != PaneState::Dead;
        let clock = Arc::clone(&self.clock);
        let search = self.terminal_status_mut().search(id, &instance_id, clock);
        let pane_id = id.to_owned();
        self.spawn_prompt_background(
            job,
            move || drain(&supervisor, &instance_id, seq, look_up_exit, search),
            move |core, drained| core.finish_terminal_drain(&pane_id, &started, drained),
            has_news,
        )
    }

    /// Puts what a drain job read into the screen of pane `id`. A read that no longer fits the
    /// pane (its process was replaced, it closed, or its screen moved) is dropped: the
    /// supervisor still holds the output.
    fn finish_terminal_drain(
        &mut self,
        id: &str,
        started: &Started,
        drained: Result<Drained>,
    ) -> Result<()> {
        // A failed read on a link that was replaced meanwhile says nothing about the new one.
        let Some(Drained {
            read: Read {
                output, exit_code, ..
            },
            bytes,
            reports,
        }) = self.settle_if_current(&started.supervisor, drained)?
        else {
            return Ok(());
        };
        let summary = ReadSummary {
            next_seq: output.next_seq,
            end_seq: output.end_seq,
            exited: output.exited,
            found: !bytes.is_empty() || output.gap.is_some(),
        };
        let Some(running) = self.panes.get(id) else {
            return Ok(());
        };
        let saved = running.stored.clone();
        if saved.closed
            || saved.instance_id.as_deref() != Some(started.instance_id.as_str())
            || saved.sequence_base != started.sequence_base
            || running.screen.next_offset() != started.next
            || self.agents.has(id)
            || self.capture_restore_pending(id)
        {
            return Ok(());
        }
        let running = errors::invariant(
            self.panes.get_mut(id),
            "Pane disappeared while polling output",
        )?;
        let from = saved
            .sequence_base
            .checked_add(output.from_seq)
            .ok_or_else(|| errors::internal("Output offset exhausted"))?;
        let dropped = from.saturating_sub(running.screen.next_offset());
        if dropped > 0 {
            running.screen.append_deferred(SharedRecord::Gap {
                from: running.screen.next_offset(),
                to: from,
            })?;
        }
        let bytes = Arc::new(bytes);
        if !bytes.is_empty() {
            running.screen.append_deferred(SharedRecord::Data {
                offset: from,
                bytes: Arc::clone(&bytes),
            })?;
        }
        self.watch.note_read(&started.instance_id, &summary);
        if summary.found {
            self.foreground_mut().note_output(id);
            crate::keep_awake::note_output(self, id);
            terminal_writes::owe(self, id);
        }
        if (dropped > 0 || !bytes.is_empty()) && self.terminal_captures.contains_key(id) {
            self.observe_terminal(id, dropped, bytes)?;
        }
        if output.exited && output.next_seq >= output.end_seq && saved.pane.state != PaneState::Dead
        {
            let mut dead = saved;
            dead.pane.exit_code = exit_code;
            dead.pane.state = PaneState::Dead;
            dead.pane.phrase = "Shell exited".into();
            self.terminal_status_mut().forget(id);
            self.save_runtime(id, dead)?;
        } else {
            terminal_status::take_reports(self, id, &started.instance_id, reports)?;
        }
        self.acknowledge_when_durable(id, &started.instance_id)
    }

    /// Flushes the output of pane `id` that is written, and then tells the supervisor it may drop it.
    /// Both run off the lock, one job at a time per pane; what is written while it runs is flushed by
    /// the next one. An agent's output is decoded from its log, so what its supervisor is told is
    /// decided once the flush ended ([`Core::acknowledge_agent`]).
    pub(crate) fn acknowledge_when_durable(&mut self, id: &str, instance_id: &str) -> Result<()> {
        let job = flush_job(id);
        if !self.background.accepts(&job) {
            return Ok(());
        }
        let Some((durable, base)) = self.panes.get_mut(id).and_then(|running| {
            let durable = running.screen.take_durable()?;
            Some((durable, running.stored.sequence_base))
        }) else {
            return Ok(());
        };
        let terminal = !self.agents.has(id);
        let tell = match terminal.then(|| self.supervisor()).transpose() {
            Ok(supervisor) => supervisor.map(|supervisor| {
                // Output of a process before this one says nothing to this one's supervisor.
                let seq = durable.through.saturating_sub(base);
                let instance_id = instance_id.to_owned();
                (supervisor, Request::Ack { instance_id, seq })
            }),
            Err(error) => {
                if let Some(running) = self.panes.get_mut(id) {
                    running.screen.restore_durable(&durable);
                }
                return Err(error);
            }
        };
        let pane_id = id.to_owned();
        let durable = Arc::new(durable);
        let (waiting, applying) = (Arc::clone(&durable), Arc::clone(&durable));
        let started = self.spawn_background(
            job,
            move || {
                // With nothing written to the disk (recording is off) there is nothing to wait
                // for.
                if waiting.pending() {
                    waiting.flush()?;
                }
                Ok(tell.map(|(supervisor, request)| {
                    let told = supervisor.call(request);
                    (supervisor, told)
                }))
            },
            move |core, flushed| match flushed {
                Ok(told) => {
                    if let Some(running) = core.panes.get_mut(&pane_id) {
                        running.screen.note_flushed(&applying);
                    }
                    core.acknowledge_agent(&pane_id);
                    let acknowledged = told.map_or(Ok(true), |(used, told)| {
                        let settled = core.settle_if_current(&used, told);
                        settled.map(|told| told.is_some())
                    });
                    if let Some(running) = core.panes.get_mut(&pane_id) {
                        if !matches!(acknowledged, Ok(true)) {
                            // The flush is done: only the acknowledgement is owed again.
                            running.screen.owe_acknowledgement(&applying);
                        } else if running.screen.written_unacknowledged().is_some() {
                            // Written while this ran, which kept its flush from starting.
                            core.posts()
                                .post(format!("pane.flush_next:{pane_id}"), move |core| {
                                    terminal_writes::acknowledge(core, &pane_id)
                                });
                        }
                    }
                    acknowledged.map(drop)
                }
                Err(error) => {
                    // The next flush retries what this one could not do.
                    if let Some(running) = core.panes.get_mut(&pane_id) {
                        running.screen.restore_durable(&applying);
                    }
                    Err(error)
                }
            },
        );
        if let Err(error) = started {
            // No flush runs: the next tick asks again. The other panes are not held up by it.
            if let Some(running) = self.panes.get_mut(id) {
                running.screen.restore_durable(&durable);
            }
            log::failure("engine.terminal_flush_not_started", &error);
        }
        Ok(())
    }

    /// Moves new terminal and agent output from the supervisor into each
    /// pane's screen. This is the terminal path. What the supervisor refuses about one pane fails
    /// the round once the others were served.
    pub(crate) fn drain_panes(&mut self) -> Result<()> {
        self.sweep_watch();
        let ids: Vec<_> = self
            .panes
            .iter()
            .filter(|(_, p)| !p.stored.closed && p.stored.instance_id.is_some())
            .map(|(id, _)| id.clone())
            .collect();
        let mut round = Ok(());
        for id in ids {
            // Its output waits in the supervisor until the capture it belongs to is restored.
            if self.capture_restore_pending(&id) {
                continue;
            }
            // A tick woken by a read polls the agents and the panes a notice marked.
            if self.polling_woken() && !self.agents.has(&id) && !self.pane_marked(&id) {
                continue;
            }
            let drained = if self.agents.has(&id) {
                let polled = self.poll_agent(&id);
                self.settle_agent_poll(&id, polled)
            } else {
                self.drain_terminal(&id)
            };
            match drained {
                Err(error) if errors::supervisor_refused_a_pane(&error) => round = Err(error),
                other => other?,
            }
        }
        round
    }
}

#[cfg(test)]
mod tests;
