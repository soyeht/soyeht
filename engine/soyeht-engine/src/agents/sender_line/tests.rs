//! The parents of a sender, in a tree of processes that stands in for the computer's.

use super::*;
use crate::{
    hooks::Hooks,
    outbox,
    terminal_foreground::tests::{Programs, program},
    test_panes::{insert_agent_pane, insert_terminal_pane, insert_workspace},
};
use serde_json::json;
use soyeht_protocol::ErrorKind;
use soyeht_store::terminal_messages;
use std::{collections::BTreeMap, sync::Mutex};

const SERVER: &str = "/home/x/.codex/packages/app-server-daemon/releases/0.179.0-x/bin/codex app-server --listen unix:// --managed-daemon";
const SENDER: u32 = 100;
const PANE_SHELL: u32 = 50;

/// A process: its parent, its start and its command line.
type Member = (Option<u32>, u64, &'static str);
type Change = Box<dyn FnOnce(&mut BTreeMap<u32, Member>) + Send>;

#[derive(Default)]
struct Tree {
    members: Mutex<BTreeMap<u32, Member>>,
    /// What happens right after the program of a process was read.
    change: Mutex<Option<(u32, Change)>>,
    /// Processes of another user, which the system keeps to itself.
    kept: Vec<u32>,
}

impl Tree {
    /// `line` from the sender up, each the child of the next; the last is the child of the
    /// system's first process. The pane's shell is [`PANE_SHELL`] where a line holds it.
    fn of(line: &[(u32, &'static str)]) -> Self {
        let parents = line.iter().skip(1).map(|(pid, _)| *pid).chain([1]);
        let members = line
            .iter()
            .zip(parents)
            .map(|((pid, command), parent)| (*pid, (Some(parent), u64::from(*pid), *command)));
        Self {
            members: Mutex::new(members.collect()),
            ..Self::default()
        }
    }

    fn changing(mut self, after: u32, change: Change) -> Self {
        self.change = Mutex::new(Some((after, change)));
        self
    }

    fn read(&self) -> Line {
        read(self, SENDER, u64::from(SENDER), Some(PANE_SHELL))
    }
}

impl Processes for Tree {
    fn link(&self, pid: u32) -> io::Result<Link> {
        if self.kept.contains(&pid) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let members = self.members.lock().unwrap();
        let (parent, started, _) = members.get(&pid).ok_or(io::ErrorKind::NotFound)?;
        Ok(Link {
            parent: *parent,
            started: *started,
        })
    }

    fn program(&self, pid: u32) -> io::Result<Program> {
        let mut members = self.members.lock().unwrap();
        let (_, _, command) = *members.get(&pid).ok_or(io::ErrorKind::NotFound)?;
        let mut change = self.change.lock().unwrap();
        if change.as_ref().is_some_and(|(after, _)| *after == pid) {
            change.take().unwrap().1(&mut members);
        }
        Ok(Program {
            pid,
            parent: None,
            executable: None,
            arguments: command.split(' ').map(str::to_owned).collect(),
        })
    }
}

fn is_shared(line: &Line) -> bool {
    matches!(line, Line::Shared(by) if by.private_command == "codex --no-daemon")
}

#[test]
fn a_shared_server_among_the_parents_is_found_at_any_depth() {
    for line in [
        vec![(SENDER, "soyeht message"), (90, SERVER)],
        vec![
            (SENDER, "soyeht message"),
            (95, "/bin/bash -lc x"),
            (92, "sh run.sh"),
            (90, SERVER),
        ],
        // The server was started by the harness of the first pane, whose binding it holds.
        vec![
            (SENDER, "soyeht message"),
            (95, "/bin/bash -lc x"),
            (90, SERVER),
            (60, "codex"),
            (PANE_SHELL, "zsh"),
        ],
        // The pane's own process is the server.
        vec![(SENDER, "soyeht message"), (PANE_SHELL, SERVER)],
    ] {
        let read = Tree::of(&line).read();
        assert!(is_shared(&read), "{read:?} for {line:?}");
    }
}

#[test]
fn a_sender_with_no_shared_server_above_it_passes() {
    for line in [
        vec![(SENDER, "soyeht message"), (PANE_SHELL, "zsh")],
        // The harness was started without its shared server.
        vec![
            (SENDER, "soyeht message"),
            (95, "/bin/bash -lc x"),
            (60, "codex --no-daemon"),
            (PANE_SHELL, "zsh"),
        ],
        // What started the pane's own process is not asked: Soyeht itself may run below one.
        vec![
            (SENDER, "soyeht message"),
            (PANE_SHELL, "zsh"),
            (40, "soyeht-ptyd"),
            (30, SERVER),
        ],
        // A program that detached from its pane.
        vec![(SENDER, "soyeht message"), (95, "sh job.sh")],
    ] {
        assert_eq!(Tree::of(&line).read(), Line::Clear, "{line:?}");
    }
    // A process of another user ends the line: the server is the person's own.
    let mut tree = Tree::of(&[(SENDER, "soyeht message"), (95, "sudo"), (90, SERVER)]);
    tree.kept = vec![95];
    assert_eq!(tree.read(), Line::Clear);
}

/// Nothing in the system still says who started a process whose parent has ended, and it looks
/// like any program that detached on purpose, which may speak for its pane.
#[test]
fn a_sender_whose_parent_ended_before_the_check_passes() {
    let tree = Tree::of(&[(SENDER, "soyeht message"), (95, "bash -c x"), (90, SERVER)]);
    let mut members = tree.members.lock().unwrap();
    members.remove(&95);
    members.insert(SENDER, (Some(1), u64::from(SENDER), "soyeht message"));
    drop(members);
    assert_eq!(tree.read(), Line::Clear);
}

#[test]
fn a_line_that_changes_while_it_is_read_is_read_again() {
    let line = [(SENDER, "soyeht message"), (95, "bash -c x"), (90, SERVER)];
    // The number of the parent goes to another process after it ended; the sender is the server's.
    let tree = Tree::of(&line).changing(
        95,
        Box::new(|members| {
            members.insert(95, (Some(1), 500, "vim"));
            members.insert(SENDER, (Some(90), u64::from(SENDER), "soyeht message"));
        }),
    );
    let read = tree.read();
    assert!(is_shared(&read), "{read:?}");
}

#[test]
fn a_line_that_cannot_be_read_to_its_end_is_not_taken_for_a_good_one() {
    // The number of the sender names another process now, which started later.
    let line = [(SENDER, "vim"), (PANE_SHELL, "zsh")];
    let earlier = u64::from(SENDER) - 1;
    let reused = read(&Tree::of(&line), SENDER, earlier, Some(PANE_SHELL));
    assert_eq!(reused, Line::Changed);
    // The sender is gone.
    assert_eq!(Tree::default().read(), Line::Changed);
    // The system shows no parent of the sender, though it still names one.
    let tree = Tree::of(&[(SENDER, "soyeht message"), (95, "bash -c x")]);
    tree.members.lock().unwrap().remove(&95);
    assert_eq!(tree.read(), Line::Hidden);
    // A line with no end.
    let tree = Tree::of(&[(SENDER, "a"), (95, "b")]);
    let looped = (Some(SENDER), 95, "b");
    tree.members.lock().unwrap().insert(95, looped);
    assert_eq!(tree.read(), Line::Hidden);
}

/// Only what a retry can cure asks for one.
#[test]
fn a_refusal_says_to_try_again_only_when_that_can_help() {
    let words = |line: &Line| refusal(line).to_string();
    assert!(words(&Line::Changed).ends_with("Try again"));
    let hidden = words(&Line::Hidden);
    assert!(hidden.contains("cannot read the processes above this command"));
    assert!(!hidden.contains("Try again"), "{hidden}");
}

const WORKSPACE: &str = "workspace";

struct Computer(Arc<Tree>);

impl Hooks for Computer {
    fn processes(&self) -> Option<Arc<dyn Processes>> {
        Some(self.0.clone())
    }
}

/// A terminal pane, an agent pane that takes messages, and connections with the terminal's binding.
struct Rig {
    core: Core,
    terminal: String,
    _outboxes: Vec<outbox::Receiver>,
    folder: crate::test_paths::Folder,
}

impl Rig {
    fn new(line: &[(u32, &'static str)]) -> Self {
        let folder = crate::test_paths::scratch_folder("sender");
        let hooks = Arc::new(Computer(Arc::new(Tree::of(line))));
        let mut core = Core::open_with(&folder, hooks).unwrap();
        core.background = crate::offload::Background::inline();
        insert_workspace(&mut core, WORKSPACE, &folder);
        let terminal = insert_terminal_pane(&mut core, &folder, "shell", false);
        let shell = &mut core.panes.get_mut(&terminal).unwrap().stored;
        shell.pane.pid = Some(PANE_SHELL);
        insert_agent_pane(&mut core, &folder, "target", WORKSPACE);
        Self {
            core,
            terminal,
            _outboxes: vec![],
            folder,
        }
    }

    /// A connection that `process` opened with the terminal pane's binding.
    fn connect(&mut self, process: PeerProcess) -> String {
        let stored = &self.core.panes[&self.terminal].stored;
        let binding = crate::pane_binding::binding_of(&self.core.engine_key, stored);
        let (sender, receiver) = outbox::channel();
        self._outboxes.push(receiver);
        let connection = self.core.connect(true, false, sender).unwrap();
        self.core.clients.get_mut(&connection).unwrap().process = process;
        let hello = json!({"jsonrpc":"2.0","id":1,"method":"hello","params":{
            "client":"soyeht","clientVersion":"1","protocolVersion":1,"binding":binding}});
        self.core.dispatch(&connection, hello).unwrap();
        connection
    }

    fn request(key: &str) -> Value {
        json!({"jsonrpc":"2.0","id":2,"method":method::AGENT_MESSAGE,
            "params":{"targetPaneId":"target","text":"hello","idempotencyKey":key}})
    }

    fn send(&mut self, connection: &str, key: &str) -> Result<Value> {
        match self.core.dispatch_inline(connection, Self::request(key))? {
            Outcome::Reply(value) => Ok(value),
            _ => panic!("no reply"),
        }
    }

    /// The terminal pane `Builder`, which runs a harness nobody has read yet.
    fn builder(&mut self) -> Programs {
        let programs = Programs::default();
        self.core.link_supervisor(programs.supervisor());
        insert_terminal_pane(&mut self.core, &self.folder, "Builder", false);
        let harness = program(12, "/nowhere/bin/opencode", &["opencode"]);
        programs.set("Builder-instance", vec![harness]);
        programs
    }

    fn for_builder(key: &str) -> Value {
        let mut request = Self::request(key);
        request["params"]["targetPaneId"] = json!("Builder-pane");
        request
    }

    /// How many messages of the terminal pane wait for `Builder`.
    fn stored(&self) -> usize {
        let open =
            terminal_messages::open_of(&self.core.store, "Builder-pane", &self.terminal, 0, "");
        open.unwrap().total
    }

    fn queued(&self) -> usize {
        self.core.agents.get("target").unwrap().state.queue.len()
    }
}

fn known() -> PeerProcess {
    PeerProcess::Known {
        pid: SENDER,
        started: u64::from(SENDER),
    }
}

#[test]
fn a_message_from_a_shared_server_is_refused_with_the_way_to_send_it() {
    let mut rig = Rig::new(&[(SENDER, "soyeht message"), (95, "bash"), (90, SERVER)]);
    let connection = rig.connect(known());
    let error = rig.send(&connection, "one").unwrap_err();
    assert_eq!(errors::kind(&error), ErrorKind::SenderUnidentified);
    let words = error.to_string();
    assert!(words.contains("`codex --no-daemon`"), "{words}");
    assert_eq!(rig.queued(), 0);
    // A connection whose process the system did not name is not taken for a good one either.
    let connection = rig.connect(PeerProcess::Unknown);
    let error = rig.send(&connection, "two").unwrap_err();
    assert_eq!(errors::kind(&error), ErrorKind::SenderUnidentified);
    assert_eq!(rig.queued(), 0);
}

#[test]
fn a_message_from_the_pane_itself_is_sent_once() {
    let mut rig = Rig::new(&[(SENDER, "soyeht message"), (PANE_SHELL, "zsh")]);
    let connection = rig.connect(known());
    let sent = rig.send(&connection, "one").unwrap();
    assert_eq!(sent["queued"], true);
    assert_eq!(rig.send(&connection, "one").unwrap(), sent);
    assert_eq!(rig.queued(), 1);
    // A system that names no process has nothing to read (Windows).
    let connection = rig.connect(PeerProcess::Unnamed);
    assert_eq!(rig.send(&connection, "two").unwrap()["queued"], true);
}

/// While the parents are read no lock is held, so the engine can have moved on.
#[test]
fn what_changed_while_the_parents_were_read_counts() {
    let mut rig = Rig::new(&[(SENDER, "soyeht message"), (PANE_SHELL, "zsh")]);
    let connection = rig.connect(known());
    let pending = |rig: &mut Rig, key| {
        let asked = rig.core.dispatch(&connection, Rig::request(key)).unwrap();
        let Outcome::Offload(offload) = asked else {
            panic!("the parents were read under the Core lock");
        };
        offload
    };
    // The same request, sent a second time, was answered meanwhile.
    let late = pending(&mut rig, "one");
    let sent = rig.send(&connection, "one").unwrap();
    let Outcome::Reply(again) = late.run_inline(&mut rig.core).unwrap() else {
        panic!("no reply");
    };
    assert_eq!(again, sent);
    assert_eq!(rig.queued(), 1);
    // The pane runs another process now.
    let late = pending(&mut rig, "two");
    let terminal = rig.terminal.clone();
    let shell = rig.core.panes.get_mut(&terminal).unwrap();
    shell.stored.pane.generation += 1;
    let error = late.run_inline(&mut rig.core).err().unwrap();
    assert_eq!(errors::kind(&error), ErrorKind::Unauthorized);
    assert_eq!(rig.queued(), 1);
}

/// Such a message waits twice: for the parents of its sender, then for what the terminals run.
#[test]
fn a_message_for_a_terminal_is_stored_once_its_sender_was_checked() {
    for (line, stored) in [
        (vec![(SENDER, "soyeht message"), (90, SERVER)], 0),
        (vec![(SENDER, "soyeht message"), (PANE_SHELL, "zsh")], 1),
    ] {
        let mut rig = Rig::new(&line);
        let programs = rig.builder();
        let connection = rig.connect(known());
        let answer = rig
            .core
            .dispatch_inline(&connection, Rig::for_builder("one"));
        match answer {
            Ok(_) => assert_eq!(stored, 1),
            Err(error) => {
                assert_eq!(errors::kind(&error), ErrorKind::SenderUnidentified);
                assert_eq!(stored, 0);
            }
        }
        // The terminals are not even asked for a sender that is refused.
        assert_eq!(programs.asked(), stored);
        assert_eq!(rig.stored(), stored);
    }
}

/// While the terminals are read no lock is held either, whatever the system told of the sender.
#[test]
fn a_pane_that_runs_another_process_after_the_terminals_were_read_sends_nothing() {
    let mut rig = Rig::new(&[]);
    let programs = rig.builder();
    let connection = rig.connect(PeerProcess::Unnamed);
    let pending = ["one", "two"].map(|key| {
        let asked = rig.core.dispatch(&connection, Rig::for_builder(key));
        let Outcome::Offload(scan) = asked.unwrap() else {
            panic!("the terminals were read under the Core lock");
        };
        scan
    });
    // The first request, sent a second time, was answered meanwhile. The other was not.
    rig.core
        .dispatch_inline(&connection, Rig::for_builder("one"))
        .unwrap();
    assert_eq!(rig.stored(), 1);
    let terminal = rig.terminal.clone();
    let shell = rig.core.panes.get_mut(&terminal).unwrap();
    shell.stored.pane.generation += 1;
    for scan in pending {
        let error = scan.run_inline(&mut rig.core).err().unwrap();
        assert_eq!(errors::kind(&error), ErrorKind::Unauthorized);
    }
    assert_eq!(programs.asked(), 3);
    assert_eq!(rig.stored(), 1);
}
