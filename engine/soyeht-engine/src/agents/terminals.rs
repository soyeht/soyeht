use super::{Changes, effects, transcript};
use crate::{
    core::Core,
    errors::{self, Result},
    ports::StorePort,
    process_start::Started,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use soyeht_protocol::{ErrorKind, TerminalOutput, TranscriptKind, TranscriptRole};
use soyeht_ptyd::wire::{ProcessKind, Request, Spawn};
use soyeht_store::agents::NativeRequest;
use std::{collections::BTreeMap, path::Path};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Terminal {
    pub spawn: Spawn,
    pub instance_id: Option<String>,
    pub supervisor_id: Option<String>,
    pub bytes: String,
    pub from: u64,
    pub next: u64,
    pub limit: usize,
    pub truncated: bool,
    /// -1 is a process that ended with no status: a signal ended it, or the supervisor lost it.
    pub exit_code: Option<i64>,
    pub message_seq: Option<u64>,
}

/// The supervisor carries the status in 32 signed bits; Windows has the high bit set in the code of
/// a crash (0xC0000005) and shows the number unsigned. -1 is the supervisor's word for no status.
fn shown_exit_code(code: i64) -> i64 {
    match i32::try_from(code) {
        Ok(code) if code != -1 => i64::from(code.cast_unsigned()),
        _ => code,
    }
}

fn releasing_terminals(store: &impl StorePort, pane: &str) -> Result<Vec<String>> {
    Ok(store
        .agent_open_requests(pane)
        .map_err(errors::storage)?
        .into_iter()
        .filter(|request| request.method == "terminal/release")
        .filter_map(|request| request.params["terminalId"].as_str().map(str::to_owned))
        .collect())
}

impl Terminal {
    /// The ledger entry that holds this terminal's process until it is closed, if it has one.
    pub(crate) fn retirement(&self) -> Option<super::state::RetiredAgentProcess> {
        Some(super::state::RetiredAgentProcess {
            instance_key: self.spawn.instance_key.clone(),
            instance_id: self.instance_id.clone()?,
            supervisor_id: self.supervisor_id.clone()?,
        })
    }

    fn prepare(
        request: &NativeRequest,
        cwd: &str,
    ) -> std::result::Result<Self, soyeht_acp::RpcError> {
        let command = request.params["command"]
            .as_str()
            .filter(|s| !s.is_empty() && !s.contains('\0'))
            .ok_or_else(|| effects::failure("Terminal command is required"))?;
        let mut argv = vec![command.into()];
        if let Some(args) = request.params.get("args") {
            for arg in args
                .as_array()
                .ok_or_else(|| effects::failure("Terminal arguments must be an array"))?
            {
                argv.push(
                    arg.as_str()
                        .filter(|s| !s.contains('\0'))
                        .ok_or_else(|| effects::failure("Invalid terminal argument"))?
                        .into(),
                );
            }
        }
        let path = Path::new(request.params["cwd"].as_str().unwrap_or(cwd));
        if !path.is_absolute() {
            return Err(effects::failure("Terminal directory must be absolute"));
        }
        let canonical = soyeht_platform::fs::canonicalize(path)
            .map_err(|error| effects::failure(error.to_string()))?;
        if !canonical.is_dir() {
            return Err(effects::failure("Terminal directory does not exist"));
        }
        let mut env = BTreeMap::new();
        if let Some(values) = request.params.get("env") {
            for item in values
                .as_array()
                .ok_or_else(|| effects::failure("Terminal environment must be an array"))?
            {
                let name = item["name"]
                    .as_str()
                    .filter(|s| !s.is_empty() && !s.contains(['=', '\0']))
                    .ok_or_else(|| effects::failure("Invalid environment name"))?;
                let value = item["value"]
                    .as_str()
                    .filter(|s| !s.contains('\0'))
                    .ok_or_else(|| effects::failure("Invalid environment value"))?;
                if env.insert(name.into(), value.into()).is_some() {
                    return Err(effects::failure("Duplicate environment name"));
                }
            }
        }
        let limit = match request.params.get("outputByteLimit") {
            Some(value) if !value.is_null() => value
                .as_u64()
                .ok_or_else(|| effects::failure("Invalid terminal output limit"))?
                .min(64 * 1024) as usize,
            _ => 64 * 1024,
        };
        Ok(Self {
            spawn: Spawn {
                instance_key: format!("terminal:{}", request.request_id),
                generation: request.generation,
                kind: ProcessKind::Pty,
                cwd: canonical
                    .to_str()
                    .ok_or_else(|| effects::failure("Terminal directory is not UTF-8"))?
                    .into(),
                argv,
                env,
                cols: 100,
                rows: 30,
            },
            instance_id: None,
            supervisor_id: None,
            bytes: String::new(),
            from: 0,
            next: 0,
            limit,
            truncated: false,
            exit_code: None,
            message_seq: None,
        })
    }
    fn status(&self) -> Value {
        json!({"exitCode":self.exit_code.filter(|code| *code >= 0)})
    }
    fn output(&self) -> std::result::Result<Value, soyeht_acp::RpcError> {
        let bytes = STANDARD
            .decode(&self.bytes)
            .map_err(|_| effects::failure("Stored terminal output is invalid"))?;
        let mut output = String::from_utf8_lossy(&bytes).into_owned();
        let mut truncated = self.truncated;
        if output.len() > self.limit {
            let mut cut = output.len() - self.limit;
            while !output.is_char_boundary(cut) {
                cut += 1;
            }
            output.drain(..cut);
            truncated = true;
        }
        let mut result = json!({"output":output,"truncated":truncated});
        if self.exit_code.is_some() {
            result["exitStatus"] = self.status();
        }
        Ok(result)
    }
}

impl Core {
    /// The process of the inline terminal `id` and the offset to read it from. `None` for one that
    /// has not started, and for one that ended: its final position is acknowledged once. Nothing is
    /// copied, because an ended terminal stays until the harness releases it.
    fn terminal_to_read(&mut self, pane: &str, id: &str) -> Result<Option<(String, u64)>> {
        let linked = self.ptyd.is_some();
        let running = errors::invariant(self.agents.get_mut(pane), "Agent runtime disappeared")?;
        let Some(terminal) = running.state.terminals.get(id) else {
            return Ok(None);
        };
        let (Some(instance_id), seq) = (terminal.instance_id.clone(), terminal.next) else {
            return Ok(None);
        };
        if terminal.exit_code.is_none() {
            return Ok(Some((instance_id, seq)));
        }
        if linked && running.idle.acknowledge_ended_terminal(id) {
            self.send_later(Request::Ack { instance_id, seq });
        }
        Ok(None)
    }

    pub fn poll_agent_terminals(&mut self, pane: &str) -> Result<()> {
        let ids: Vec<_> = self
            .agents
            .require(pane)?
            .state
            .terminals
            .keys()
            .cloned()
            .collect();
        if ids.is_empty() {
            return Ok(());
        }
        let releasing = releasing_terminals(&self.store, pane)?;
        for id in ids {
            if releasing.contains(&id) {
                continue;
            }
            let Some((instance_id, next)) = self.terminal_to_read(pane, &id)? else {
                continue;
            };
            // The read waits for the supervisor off the lock (ADR 0119): with none ready the
            // terminal waits for the next tick.
            let owner = crate::read_ahead::agent_terminal(pane, &id);
            let Some(read) = self.take_read(&owner, &instance_id, next, true)? else {
                continue;
            };
            let mut state = self.agent_state(pane)?;
            let saved = self.pane(pane)?.stored.clone();
            let Some(mut terminal) = state.terminals.get(&id).cloned() else {
                continue;
            };
            let output = read.output;
            let incoming = STANDARD
                .decode(&output.bytes)
                .map_err(|_| errors::ptyd_unavailable("Invalid terminal output encoding"))?;
            if output.next_seq != output.from_seq + incoming.len() as u64 {
                return Err(errors::ptyd_unavailable("Invalid terminal output offsets"));
            }
            let mut bytes = STANDARD
                .decode(&terminal.bytes)
                .map_err(|_| errors::internal("Invalid stored terminal output"))?;
            let changed = !incoming.is_empty() || output.exited || output.from_seq != terminal.next;
            if output.from_seq != terminal.next {
                bytes.clear();
                terminal.from = output.from_seq;
                terminal.truncated = true;
            }
            bytes.extend(&incoming);
            if bytes.len() > terminal.limit {
                let mut cut = bytes.len() - terminal.limit;
                while cut < bytes.len() && bytes[cut] & 0xc0 == 0x80 {
                    cut += 1;
                }
                bytes.drain(..cut);
                terminal.from += cut as u64;
                terminal.truncated = true;
            }
            terminal.next = output.next_seq;
            terminal.bytes = STANDARD.encode(&bytes);
            if output.exited && output.next_seq == output.end_seq {
                // The read looked the status up.
                terminal.exit_code = Some(read.exit_code.map_or(-1, shown_exit_code));
            } else {
                // The next read starts while the rest of the poll runs.
                self.start_read(&owner, &instance_id, terminal.next, true)?;
            }
            if !changed {
                self.send_later(Request::Ack {
                    instance_id,
                    seq: terminal.next,
                });
                continue;
            }
            let mut changes = Changes {
                replay_messages: state.phase == super::state::Phase::Loading,
                ..Changes::default()
            };
            let prior = terminal
                .message_seq
                .map(|seq| transcript::message(&self.store, &Default::default(), pane, seq))
                .transpose()?
                .flatten();
            let mut item = match prior {
                Some(item) => item,
                None => transcript::new_message(
                    &mut state,
                    saved.pane.generation,
                    TranscriptRole::Assistant,
                    TranscriptKind::Terminal,
                    String::new(),
                    false,
                )?,
            };
            item.terminal = Some(TerminalOutput {
                terminal_id: id.clone(),
                bytes: terminal.bytes.clone(),
                offset: terminal.from.to_string(),
                truncated: terminal.truncated,
                exit_code: terminal.exit_code,
            });
            item.complete = terminal.exit_code.is_some();
            terminal.message_seq = Some(transcript::sequence(&item.seq)?);
            transcript::put(&mut changes, pane, item, "terminal_output")?;
            state.terminals.insert(id, terminal.clone());
            self.commit_agent(saved, state, changes, None, json!({}))?;
            self.send_later(Request::Ack {
                instance_id,
                seq: terminal.next,
            });
        }
        Ok(())
    }
    /// Asks the supervisor to start the process of the inline terminal `id` that `request` asked
    /// for, off the lock (ADR 0126). A start already on its way is left alone.
    fn start_inline_terminal(
        &mut self,
        pane: &str,
        request: &NativeRequest,
        id: &str,
        spawn: Spawn,
    ) -> Result<()> {
        let owner = format!("{pane}:terminal:{id}");
        let (pane, request, id) = (pane.to_owned(), request.clone(), id.to_owned());
        self.start_process(&owner, spawn, &[], move |core, started| {
            core.finish_inline_terminal_start(&pane, &request, &id, started)
        })
    }

    /// Takes the answer of the start of an inline terminal under the lock: the terminal gets its
    /// process and the agent its answer, or the agent is told the harness is unavailable. The
    /// process of a terminal that was released, or of an agent that is gone, is closed.
    fn finish_inline_terminal_start(
        &mut self,
        pane: &str,
        request: &NativeRequest,
        id: &str,
        started: Started,
    ) -> Result<()> {
        let Ok(mut state) = self.agent_state(pane) else {
            // The agent is gone: a process it started is closed, and the reconciliation closes
            // the ones of its terminals that are still open.
            if let Started::Process(instance) = started {
                self.close_process(&instance.instance_id);
            }
            return Ok(());
        };
        let saved = self.pane(pane)?.stored.clone();
        let mut changes = Changes::default();
        let result = match started {
            Started::Process(instance) => {
                let Some(terminal) = state
                    .terminals
                    .get_mut(id)
                    .filter(|terminal| terminal.instance_id.is_none())
                else {
                    self.close_process(&instance.instance_id);
                    return Ok(());
                };
                terminal.instance_id = Some(instance.instance_id);
                terminal.supervisor_id = Some(instance.supervisor_id);
                Ok(json!({"terminalId":id}))
            }
            Started::Failed(error) if errors::kind(&error) == ErrorKind::HarnessUnavailable => {
                // This explicit supervisor result proves that no process survived. Ambiguous
                // transport/storage failures still retain the spawn key for reconciliation.
                state.terminals.remove(id);
                Err(effects::failure(error.to_string()))
            }
            // The request stays open and the next poll starts it again.
            Started::Failed(error) => return Err(error),
            Started::Stale => return Ok(()),
        };
        effects::finish(request, result, &mut changes);
        self.commit_agent(saved, state, changes, None, json!({}))
            .map(drop)
    }

    pub fn run_native_terminals(&mut self, pane: &str) -> Result<()> {
        self.poll_agent_terminals(pane)?;
        let requests = self
            .store
            .agent_open_requests(pane)
            .map_err(errors::storage)?;
        // A command the agent asks for sees the files it asked to write before it.
        let writing = requests
            .iter()
            .find(|r| r.method == effects::file_work::WRITE)
            .map_or(u64::MAX, |write| write.source_seq);
        for request in requests
            .into_iter()
            .filter(|r| r.method.starts_with("terminal/"))
            .filter(|r| r.method != "terminal/create" || r.source_seq < writing)
            .take(8)
        {
            let mut state = self.agent_state(pane)?;
            let saved = self.pane(pane)?.stored.clone();
            let mut changes = Changes::default();
            let result = if request.method == "terminal/create" {
                let id = request.request_id.clone();
                if !state.terminals.contains_key(&id) {
                    let prepared = if state.terminals.len() >= 16 {
                        Err(effects::failure("Inline terminal limit reached"))
                    } else {
                        Terminal::prepare(&request, &saved.pane.cwd)
                    };
                    match prepared {
                        Ok(terminal) => {
                            state.terminals.insert(id, terminal);
                            // Reserve the spawn key before calling the supervisor.
                            self.commit_agent(saved, state, changes, None, json!({}))?;
                            continue;
                        }
                        Err(error) => {
                            effects::finish(&request, Err(error), &mut changes);
                            self.commit_agent(saved, state, changes, None, json!({}))?;
                            continue;
                        }
                    }
                }
                let terminal = state
                    .terminals
                    .get(&id)
                    .ok_or_else(|| errors::internal("Reserved inline terminal disappeared"))?;
                if terminal.instance_id.is_none() {
                    // The supervisor starts it off the lock; the request is answered when it has.
                    self.start_inline_terminal(pane, &request, &id, terminal.spawn.clone())?;
                    continue;
                }
                Ok(json!({"terminalId":id}))
            } else if let Some(id) = request.params["terminalId"]
                .as_str()
                .filter(|id| state.terminals.contains_key(*id))
            {
                let terminal = &state.terminals[id];
                match request.method.as_str() {
                    "terminal/output" => terminal.output(),
                    "terminal/wait_for_exit" => {
                        if terminal.exit_code.is_none() {
                            continue;
                        }
                        Ok(terminal.status())
                    }
                    "terminal/kill" | "terminal/release" => {
                        let instance_id = terminal
                            .instance_id
                            .clone()
                            .ok_or_else(|| errors::pane_busy("Terminal is still starting"))?;
                        let retired = terminal.retirement();
                        if request.method == "terminal/kill" && self.ptyd.is_none() {
                            // Nothing can be sent: the agent is told, not given a success.
                            Err(effects::failure("The supervisor is not connected"))
                        } else if request.method == "terminal/kill" {
                            // The terminal stays in the state: a kill that fails leaves a
                            // process the agent can still release.
                            self.send_later(Request::Kill { instance_id });
                            Ok(json!({}))
                        } else {
                            // The ledger holds the process until the supervisor has closed it,
                            // whether or not there is a link now.
                            state.retired_processes.extend(retired);
                            state.terminals.remove(id);
                            self.forget_reads(&crate::read_ahead::agent_terminal(pane, id));
                            Ok(json!({}))
                        }
                    }
                    _ => Err(effects::failure("Unknown terminal method")),
                }
            } else {
                Err(effects::failure("Terminal does not belong to this session"))
            };
            effects::finish(&request, result, &mut changes);
            self.commit_agent(saved, state, changes, None, json!({}))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_panes::{Answering, core_with_agent, pty_spawn};
    use soyeht_ptyd::wire::{Instance, Output, Response};

    fn empty_terminal(key: &str) -> Terminal {
        serde_json::from_value(json!({
            "spawn": pty_spawn(key), "instance_id": "term-proc", "supervisor_id": "answering",
            "bytes": "", "from": 0, "next": 0, "limit": 1024, "truncated": false,
            "exit_code": null, "message_seq": null
        }))
        .unwrap()
    }

    #[test]
    fn a_crash_on_windows_keeps_its_code_and_a_signal_has_none() {
        for (wire_code, expected) in [
            (Some(0xC000_0005_u32.cast_signed()), Some(3_221_225_477_i64)),
            (Some(-1), None),
            (None, None),
        ] {
            let (mut core, root) = core_with_agent(&[]);
            let terminals = &mut core.agents.get_mut("agent").unwrap().state.terminals;
            terminals.insert("t1".into(), empty_terminal("t1-key"));
            core.link_supervisor(Box::new(Answering(move |request| {
                let reply = match request {
                    Request::Drain { from_seq, .. } => Response::Output(Output {
                        from_seq,
                        next_seq: from_seq,
                        end_seq: from_seq,
                        bytes: String::new(),
                        gap: None,
                        exited: true,
                    }),
                    Request::List => Response::Instances(vec![Instance {
                        instance_id: "term-proc".into(),
                        supervisor_id: "answering".into(),
                        spawn: pty_spawn("t1-key"),
                        pid: 9,
                        closed: false,
                        exit_code: wire_code,
                    }]),
                    _ => Response::Ok,
                };
                Ok(reply)
            })));
            core.poll_agent_terminals("agent").unwrap();
            core.poll_agent_terminals("agent").unwrap();
            let terminal = &core.agents.agent("agent").state.terminals["t1"];
            assert!(terminal.exit_code.is_some(), "{wire_code:?}");
            assert_eq!(
                terminal.output().unwrap()["exitStatus"]["exitCode"],
                json!(expected)
            );
            let seq = terminal.message_seq.unwrap();
            let message = core.store.agent_message("agent", seq).unwrap().unwrap();
            assert!(message.complete);
            crate::test_paths::remove_after(core, root);
        }
    }

    #[test]
    fn an_ended_terminal_is_acknowledged_once_without_cloning_state() {
        let (mut core, root) = core_with_agent(&[]);
        let mut ended = empty_terminal("t1-key");
        (ended.exit_code, ended.next) = (Some(0), 42);
        let terminals = &mut core.agents.get_mut("agent").unwrap().state.terminals;
        terminals.insert("t1".into(), ended.clone());
        let acks = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = std::sync::Arc::clone(&acks);
        core.link_supervisor(Box::new(Answering(move |request| {
            if let Request::Ack { seq, .. } = request {
                seen.lock().unwrap().push(seq);
            }
            Ok(Response::Ok)
        })));
        let clones = crate::agents::idle::tests::CLONES.with(std::cell::Cell::get);
        for _ in 0..4 {
            core.poll_agent_terminals("agent").unwrap();
        }
        assert_eq!(*acks.lock().unwrap(), [42]);
        let after = crate::agents::idle::tests::CLONES.with(std::cell::Cell::get);
        assert_eq!(after - clones, 0);
        // Removing the terminal drops its remembered acknowledgement so the set cannot grow.
        let mut state = core.agent_state("agent").unwrap();
        state.terminals.remove("t1");
        let saved = core.pane("agent").unwrap().stored.clone();
        core.commit_agent(saved, state, Changes::default(), None, json!({}))
            .unwrap();
        let terminals = &mut core.agents.get_mut("agent").unwrap().state.terminals;
        terminals.insert("t1".into(), ended);
        core.poll_agent_terminals("agent").unwrap();
        assert_eq!(*acks.lock().unwrap(), [42, 42]);
        crate::test_paths::remove_after(core, root);
    }
}
