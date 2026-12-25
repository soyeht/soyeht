//! A commit that fails changes nothing in memory (ADR 0227): the request that made it is refused, no
//! client hears of the change, what the engine answers to reads is what it answered before, and the
//! same request is taken once the store commits again.
//!
//! Every method of the contract that changes something is in [`cases`], so a new one fails the test
//! until it has a case.

use crate::{
    core::Core,
    dispatch::Outcome,
    errors,
    offload::SharedPort,
    ports::testing::{FixedClock, Worktrees},
    test_panes,
};
use serde_json::{Value, json};
use soyeht_protocol::{ErrorKind, Role, frame::Frame, method};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    sync::Arc,
};

mod cases;
mod setup;

/// A workspace with a terminal, an agent that is ready for work, and the person at the computer.
struct Rig {
    core: Core,
    folder: crate::test_paths::Folder,
    person: String,
    /// The connection the tried request comes from: the person's, when a case names no other.
    asker: String,
    workspace: String,
    terminal: String,
    keys: u32,
}

const AGENT: &str = "agent";
/// How many events there are, among what is [`Rig::seen`].
const EVENTS: &str = "events";

/// Makes the params of a request, with what they name in place.
type Setup = fn(&mut Rig) -> Value;

/// What a request that changes something is tried with.
enum Case {
    /// What it changes is in the store and in memory.
    Commits(Setup),
    /// The same, but nothing that is looked at here shows it, and what it is.
    OutOfSight(&'static str, Setup),
    /// It writes a file before the commit that stores its answer. The reads named here show that
    /// file, so they may change; nothing else may.
    ChangesAFile(&'static [&'static str], Again, Setup),
    /// It is not sent, and why nothing is missed by that.
    NotSent(&'static str),
}
use Case::{ChangesAFile, Commits, NotSent, OutOfSight};

/// What the same request comes to when it is sent once more, and the store commits.
enum Again {
    Taken,
    /// The first try left something behind, or used something up, that this one needs.
    Refused(ErrorKind),
}
use Again::{Refused, Taken};

impl Rig {
    fn new() -> Self {
        let folder =
            crate::test_paths::Folder::new(crate::supervisor_link::tests::short_directory());
        let mut core = Core::open_with(&folder, Arc::new(setup::StandIns)).unwrap();
        core.background = crate::offload::Background::inline();
        core.link_supervisor(Box::new(test_panes::Spawning {
            failures: Default::default(),
            spawns: 0,
            close_failure: None,
        }));
        core.worktrees = SharedPort::new(Box::new(Worktrees { failures: 0 }));
        let person = test_panes::connect_as(&mut core, Role::HumanLocal, None);
        let mut rig = Self {
            core,
            folder,
            asker: person.clone(),
            person,
            workspace: String::new(),
            terminal: String::new(),
            keys: 0,
        };
        let project = rig.folder.join("project");
        fs::create_dir(&project).unwrap();
        fs::write(project.join("notes.txt"), setup::WRITTEN).unwrap();
        let made = rig.send(
            method::WORKSPACE_CREATE,
            json!({"name":"project","path":project.to_string_lossy()}),
        );
        rig.workspace = text(&made["workspace"]["workspaceId"]);
        let pane = rig.send(
            method::PANE_CREATE,
            json!({"workspaceId":rig.workspace,"mode":"terminal"}),
        );
        rig.terminal = text(&pane["paneId"]);
        test_panes::insert_agent_pane(&mut rig.core, &project, AGENT, &rig.workspace);
        rig
    }

    fn ask(&mut self, method: &str, params: &Value) -> errors::Result<Outcome> {
        let person = self.person.clone();
        self.ask_as(&person, method, params)
    }

    fn ask_as(&mut self, asker: &str, method: &str, params: &Value) -> errors::Result<Outcome> {
        let request = json!({"jsonrpc":"2.0","id":1,"method":method,"params":params});
        self.core.dispatch_inline(asker, request)
    }

    fn keyed(&mut self, mut params: Value) -> Value {
        self.keys += 1;
        params["idempotencyKey"] = json!(format!("key-{}", self.keys));
        params
    }

    /// A request that has to be taken, for what a case needs in place.
    fn send(&mut self, method: &str, params: Value) -> Value {
        let params = self.keyed(params);
        match self.ask(method, &params) {
            Ok(Outcome::Reply(value)) => value,
            Ok(_) => panic!("{method} did not reply with a value"),
            Err(error) => panic!("{method}: {error}"),
        }
    }

    /// What the engine answers to a read, without the numbers that change by themselves.
    fn look(&mut self, method: &str, params: &Value) -> Value {
        match self.ask(method, params) {
            Ok(Outcome::Reply(value)) => value,
            Ok(Outcome::Snapshot { parts, mut result }) => {
                let part = |frame: &Frame| match frame {
                    Frame::Json(bytes) => serde_json::from_slice(bytes).unwrap(),
                    _ => Value::Null,
                };
                let mut parts: Vec<Value> = parts.iter().map(part).collect();
                // The number of this snapshot, and that of the events, which are counted apart.
                for part in &mut parts {
                    part["params"]["snapshotId"].take();
                }
                result["snapshotId"].take();
                result["cursor"].take();
                json!({"parts":parts,"result":result})
            }
            Ok(_) => panic!("{method} did not reply with a value"),
            Err(error) => json!({"refused":error.to_string()}),
        }
    }

    /// What the engine answers to the reads that show what it holds, the events it has, and what it
    /// keeps in memory of each pane and agent, which some of those reads take from the store.
    fn seen(&mut self) -> BTreeMap<String, Value> {
        let (workspace, terminal) = (self.workspace.clone(), self.terminal.clone());
        let mut seen = BTreeMap::new();
        for (method, params) in [
            (method::STATE_SNAPSHOT, json!({})),
            (method::POWER_STATUS, json!({})),
            (method::HARNESS_CUSTOM_LIST, json!({})),
            (method::SKILLS_LIST, json!({})),
            (method::DEVICE_LIST, json!({})),
            (method::DEVICE_NOTICE_LIST, json!({})),
            (method::USAGE_LIST, json!({})),
            (method::AVATAR_LIST, json!({})),
            (method::MOVE_STATUS, json!({})),
            (method::EDITOR_TABS_LIST, json!({"workspaceId":workspace})),
            (
                method::TASK_LIST,
                json!({"workspaceId":workspace,"limit":50}),
            ),
            (method::PANE_QUEUE_LIST, json!({"paneId":AGENT})),
            (method::PANE_TRANSCRIPT, json!({"paneId":AGENT})),
            (method::PANE_COMMANDS_LIST, json!({"paneId":terminal})),
        ] {
            let answer = self.look(method, &params);
            seen.insert(method.to_owned(), answer);
        }
        for task in listed(&seen[method::TASK_LIST]["items"], "taskId") {
            let params = json!({"workspaceId":workspace,"taskId":task});
            seen.insert(
                format!("task {task}"),
                self.look(method::TASK_SHOW, &params),
            );
        }
        for file in listed(&seen[method::EDITOR_TABS_LIST]["tabs"], "fileId") {
            let text = json!({"fileId":file,"fromLine":0,"lineCount":100});
            let text = self.look(method::FILE_READ, &text);
            let review = json!({"fileId":file,"revision":text["file"]["revision"]});
            let review = self.look(method::FILE_DIFF, &review);
            seen.insert(format!("file {file}"), json!([text, review]));
        }
        let events = self.core.store.replay(0).unwrap().1;
        seen.insert(EVENTS.into(), json!(events.len()));
        for (id, pane) in &self.core.panes {
            seen.insert(format!("pane {id}"), json!(format!("{:?}", pane.stored)));
        }
        for (id, agent) in self.core.agents.iter() {
            seen.insert(format!("agent {id}"), json!(format!("{:?}", agent.state)));
        }
        seen
    }
}

/// The `key` of each of `items`.
fn listed(items: &Value, key: &str) -> Vec<String> {
    let items = items.as_array().into_iter().flatten();
    items.map(|item| text(&item[key])).collect()
}

fn text(value: &Value) -> String {
    value
        .as_str()
        .unwrap_or_else(|| panic!("no text: {value}"))
        .to_owned()
}

/// What is wrong with how `method` takes a failed commit, one line for each. When it `shows`, it has to
/// change something that is looked at here once it is taken: the test sees nothing of it otherwise.
fn faults(method: &str, setup: Setup, files: &[&str], again: &Again, shows: bool) -> Vec<String> {
    let mut rig = Rig::new();
    let params = setup(&mut rig);
    let params = rig.keyed(params);
    let asker = rig.asker.clone();
    test_panes::apply_until_idle(&mut rig.core);
    let mut faults = Vec::new();
    let (listener, mut receiver) = test_panes::handshaken_connection(&mut rig.core);
    rig.core.clients.get_mut(&listener).unwrap().events = true;
    let before = rig.seen();
    if rig.seen() != before {
        faults.push("the reads change by themselves".into());
    }
    test_panes::notifications(&mut receiver);

    let refusing = soyeht_store::test_support::refuse_commits();
    let answer = rig.ask_as(&asker, method, &params);
    if refusing.count() == 0 {
        faults.push("no commit was tried".into());
    }
    drop(refusing);
    match &answer {
        // A few turn the store's error into their own words, which is a refusal all the same.
        Err(error) if errors::kind(error) == ErrorKind::InternalError => {}
        Err(error) => faults.push(format!("refused for another reason: {error}")),
        Ok(_) => faults.push("taken".into()),
    }
    let told = test_panes::notifications(&mut receiver);
    if !told.is_empty() {
        faults.push(format!("the clients were told: {told:?}"));
    }
    let after = rig.seen();
    for read in before.keys().chain(after.keys()).collect::<BTreeSet<_>>() {
        let (was, is) = (before.get(read), after.get(read));
        if !files.contains(&read.as_str()) && was != is {
            faults.push(format!("{read} was {was:?}\n    and is {is:?}"));
        }
    }
    // What an account is asked for is held back for half a minute after a try, whatever came of it.
    let later = rig.core.clock.now_unix() + 60;
    rig.core.clock = Arc::new(FixedClock(later * 1_000));
    match (again, rig.ask_as(&asker, method, &params)) {
        (Taken, Ok(_)) => {
            // An event of its own is no proof: a request for what is so already tells of it too.
            let mut taken = rig.seen();
            taken.insert(EVENTS.into(), before[EVENTS].clone());
            if shows && taken == before {
                faults.push("taken, and changed nothing that is looked at".into());
            }
        }
        (Refused(kind), Err(error)) if errors::kind(&error) == *kind => {}
        (_, Ok(_)) => faults.push("taken afterwards".into()),
        (_, Err(error)) => faults.push(format!("{:?} afterwards: {error}", errors::kind(&error))),
    }
    faults
}

#[test]
fn a_failed_commit_changes_nothing_in_memory() {
    let mut wrong = Vec::new();
    for (method, case) in cases::all() {
        let (setup, files, again, shows) = match case {
            Commits(setup) => (*setup, &[][..], &Taken, true),
            OutOfSight(what, setup) => {
                assert!(!what.is_empty(), "{method} says what it changes");
                (*setup, &[][..], &Taken, false)
            }
            ChangesAFile(files, again, setup) => (*setup, *files, again, false),
            NotSent(why) => {
                assert!(!why.is_empty(), "{method} says why it is not sent");
                continue;
            }
        };
        let found = std::panic::catch_unwind(|| faults(method, setup, files, again, shows))
            .unwrap_or_else(|_| vec!["the case panicked".into()]);
        wrong.extend(found.into_iter().map(|fault| format!("{method}: {fault}")));
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn every_method_that_changes_something_has_a_case() {
    let contract: Value = serde_json::from_str(soyeht_protocol::SCHEMA).unwrap();
    let changing: BTreeSet<_> = contract["x-methods"]
        .as_object()
        .unwrap()
        .iter()
        .filter(|(_, about)| about["mutation"] == true)
        .map(|(name, _)| name.as_str())
        .collect();
    let with_a_case: BTreeSet<_> = cases::all().map(|(name, _)| *name).collect();
    assert_eq!(with_a_case, changing);
}

/// The answer of the application that shows a page is stored when it comes, long after the request.
#[test]
fn a_web_answer_whose_commit_fails_is_a_refusal() {
    let mut rig = Rig::new();
    let pane = rig.web_pane();
    let connect = |rig: &mut Rig, host: bool| {
        let (connection, receiver) = test_panes::handshaken_connection(&mut rig.core);
        rig.core.clients.get_mut(&connection).unwrap().web_host = host;
        (connection, receiver)
    };
    let (host, mut to_host) = connect(&mut rig, true);
    let (asker, mut to_asker) = connect(&mut rig, false);
    test_panes::notifications(&mut to_asker);
    let before = rig.seen();

    let params = rig.keyed(json!({"paneId":pane,"ref":"node-1"}));
    let asked = rig.ask_as(&asker, method::WEB_CLICK, &params);
    assert!(matches!(asked, Ok(Outcome::Queued)));
    let command = test_panes::messages(&mut to_host).pop().unwrap();
    let refusing = soyeht_store::test_support::refuse_commits();
    let answered = json!({"jsonrpc":"2.0","id":command["id"],
        "result":{"paneId":pane,"value":{"completed":true}}});
    rig.core.web_host_response(&host, answered).unwrap();
    drop(refusing);

    let answer = test_panes::messages(&mut to_asker).pop().unwrap();
    assert_eq!(answer["error"]["data"]["kind"], "internal_error");
    assert_eq!(rig.seen(), before);
}
