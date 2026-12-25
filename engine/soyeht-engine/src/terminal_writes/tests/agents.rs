//! The output of an agent on the way to its log: what the supervisor is told, and when.

use super::*;
use crate::{
    agents::batch::tests::{messages, text},
    offload::Background,
    screen::Screen,
    test_panes::{Answering, core_with_agent},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use soyeht_ptyd::wire::{Output, Request, Response};

const PANE: &str = "agent";

/// What the agent's process printed, and each offset the supervisor was told it may drop.
#[derive(Default)]
struct Process {
    printed: Vec<u8>,
    dropped: Vec<u64>,
}

impl Process {
    /// Answers as a supervisor that hands out at most a frame's bytes in a read.
    fn answer(&mut self, request: Request) -> Response {
        match request {
            Request::Drain { from_seq, .. } => {
                let from = usize::try_from(from_seq).unwrap();
                let to = self.printed.len().min(from + CHUNK);
                Response::Output(Output {
                    from_seq,
                    next_seq: to as u64,
                    end_seq: self.printed.len() as u64,
                    bytes: STANDARD.encode(&self.printed[from..to]),
                    gap: None,
                    exited: false,
                })
            }
            Request::Ack { seq, .. } => {
                self.dropped.push(seq);
                Response::Ok
            }
            _ => Response::Ok,
        }
    }
}

/// An agent whose process printed `printed`, on a disk that holds the writes.
fn rig(printed: String) -> (Rig, Arc<Mutex<Process>>) {
    let (mut core, root) = core_with_agent(&[]);
    let disk = Arc::new(Disk::default());
    disk.set(|state| state.holds = true);
    core.hooks = disk.clone();
    core.background = Background::default();
    core.agents.get_mut(PANE).unwrap().state.session_id = Some("s1".into());
    let process = Arc::new(Mutex::new(Process {
        printed: printed.into_bytes(),
        dropped: Vec::new(),
    }));
    let asked = Arc::clone(&process);
    core.link_supervisor(Box::new(Answering(move |request| {
        Ok(asked.lock().unwrap().answer(request))
    })));
    (Rig { core, disk, root }, process)
}

fn poll(core: &mut Core) {
    core.poll_agent(PANE).unwrap();
}

fn shown(core: &Core) -> Vec<String> {
    let messages = messages(core, 64).into_iter();
    messages.map(|message| message.text).collect()
}

/// Reads until the message is shown and the agent is at rest.
fn read_to_rest(rig: &mut Rig) {
    rig.step_until(poll, |core| {
        shown(core) == ["hello"] && core.agents.agent(PANE).is_settled(core.now_ms())
    });
}

/// The end of this agent's output is a part of a message: it is on the disk and not decoded, so the
/// supervisor keeps it.
#[test]
fn an_agents_output_is_shown_at_once_and_dropped_only_when_it_is_on_the_disk() {
    let whole = text("agent_message_chunk", "hello");
    let (mut rig, process) = rig(format!("{whole}{{\"jsonrpc\""));
    let told = || process.lock().unwrap().dropped.iter().copied().max();

    read_to_rest(&mut rig);
    drop(rig.disk.wait(|state| state.asked == [PANE]));
    assert_eq!(told().unwrap_or(0), 0, "dropped too soon");

    // The agent is at rest and is not polled: the end of the flush is what tells the supervisor.
    rig.disk.set(|state| state.holds = false);
    rig.run_until(|_| told().is_some_and(|seq| seq > 0));
    assert_eq!(told(), Some(whole.len() as u64));
    remove_after(rig.core, rig.root);
}

/// An engine that ended can leave files it wrote and never flushed: the next one flushes them with its
/// first flush, and the supervisor keeps the output until then.
#[test]
fn a_log_an_engine_before_left_is_dropped_only_after_a_flush_of_this_one() {
    let line = text("agent_message_chunk", "hello");
    let (mut rig, process) = rig(line.clone());
    let told = || process.lock().unwrap().dropped.iter().copied().max();
    let screen = &mut rig.core.panes.get_mut(PANE).unwrap().screen;
    screen
        .append_data_flushed(0, line.clone().into_bytes())
        .unwrap();
    *screen = Screen::open(&rig.root.join("sessions").join(PANE), true).unwrap();

    read_to_rest(&mut rig);
    assert_eq!(told().unwrap_or(0), 0, "dropped too soon");

    process.lock().unwrap().printed.extend(line.as_bytes());
    rig.disk.set(|state| state.holds = false);
    let step = |core: &mut Core| {
        core.agents.get_mut(PANE).unwrap().idle.touch();
        poll(core);
    };
    rig.step_until(step, |_| told() == Some(2 * line.len() as u64));
    remove_after(rig.core, rig.root);
}

/// An engine that ended before it wrote the last output of a process leaves a log that ends before
/// the output of the next process starts.
#[test]
fn a_process_that_starts_after_the_end_of_the_log_is_read_from_its_start() {
    let line = text("agent_message_chunk", "hello");
    let end = 100 + line.len() as u64;
    let (mut rig, _) = rig(line);
    rig.core.panes.get_mut(PANE).unwrap().stored.sequence_base = 100;

    rig.step_until(poll, |core| shown(core) == ["hello"]);
    assert_eq!(rig.core.panes[PANE].screen.next_offset(), end);
    remove_after(rig.core, rig.root);
}

#[test]
fn an_agent_whose_memory_waits_for_the_disk_is_read_no_further_and_goes_on() {
    let turn = [
        text("agent_message_chunk", &"x".repeat(CHUNK / 2)),
        text("agent_thought_chunk", "y"),
    ];
    let printed = turn.concat().repeat(4 * limits::TAIL_BYTES / CHUNK);
    let end = printed.len() as u64;
    let (mut rig, _) = rig(printed);

    rig.step_until(poll, |core| !core.panes[PANE].screen.has_room());
    let held = rig.core.panes[PANE].screen.next_offset();
    assert!(held <= limits::TAIL_BYTES as u64);
    // What is asked of the agent is still seen to.
    rig.core.agents.get_mut(PANE).unwrap().idle.touch();
    poll(&mut rig.core);
    let agent = rig.core.agents.agent(PANE);
    assert!(agent.is_settled(rig.core.now_ms()), "the agent stood still");
    assert_eq!(rig.core.panes[PANE].screen.next_offset(), held);

    rig.disk.set(|state| state.holds = false);
    let step = |core: &mut Core| {
        advance(core).unwrap();
        poll(core);
    };
    rig.step_until(step, |core| {
        core.panes[PANE].screen.next_offset() == end && all_written(core)
    });
    remove_after(rig.core, rig.root);
}
