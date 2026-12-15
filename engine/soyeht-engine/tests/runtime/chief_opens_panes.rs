//! `agent.pane.open` (ADR 0182, contract 23): the chief of a workspace opens panes in its own
//! workspace, and nobody else does.
use super::{task_dispatch::chief_of_a_workspace, *};
use soyeht_protocol::limits;

fn kind(answer: &Value) -> &str {
    answer["error"]["data"]["kind"]
        .as_str()
        .unwrap_or("<no error>")
}

/// A workspace whose agent pane is its chief, the connection that speaks for it and the person's.
struct Scene {
    human: Client,
    chief: String,
    workspace: String,
    socket: Stream,
    next: u64,
}

impl Scene {
    fn new(rig: &Rig) -> Self {
        let (mut human, chief, workspace, socket) = chief_of_a_workspace(rig);
        let cursor = human.snapshot().0["cursor"].clone();
        human.call("events.subscribe", json!({"since":cursor}));
        Self {
            human,
            chief,
            workspace,
            socket,
            next: 100,
        }
    }

    /// The person opens editors until the workspace holds as many panes as a chief may fill it to.
    fn fill_the_workspace(&mut self, rig: &Rig) {
        let open = self.human.section("panes").len();
        for number in 0..limits::CHIEF_OPEN_PANES_CEILING - open {
            fs::write(rig.path.join(format!("{number}.md")), "x").unwrap();
            self.human.call(
                "pane.create",
                json!({"workspaceId":self.workspace,"mode":"editor","path":format!("{number}.md"),
                    "idempotencyKey":format!("fill-{number}")}),
            );
        }
    }

    /// The chief makes a task and dispatches it to a pane of its own, in the same step.
    fn dispatch(&mut self) -> Value {
        let key = format!("dispatch-{}", self.next + 1);
        self.dispatch_keyed(&key)
    }

    /// As `dispatch`, under `key`: the same key twice is the same call sent again.
    fn dispatch_keyed(&mut self, key: &str) -> Value {
        self.next += 1;
        let params = json!({
            "workspaceId":self.workspace,"title":format!("Task {key}"),
            "mustNotChange":"Nothing outside the task",
            "executor":{"workspaceDefault":false,"harness":"test-agent"},
            "createWorktree":false,"dispatch":true,
            "idempotencyKey":key
        });
        binding_request(&mut self.socket, self.next, "task.create", params)
    }

    /// The tasks of the workspace, as the person sees them.
    fn tasks(&mut self) -> usize {
        let page = self.human.call(
            "task.list",
            json!({"workspaceId":self.workspace,"limit":100}),
        );
        page["items"].as_array().map_or(0, Vec::len)
    }

    fn open(&mut self, mut params: Value) -> Value {
        self.next += 1;
        params["idempotencyKey"] = json!(format!("open-{}", self.next));
        binding_request(&mut self.socket, self.next, "agent.pane.open", params)
    }
}

/// The refusal of a chief that would make a pane in a workspace that is full.
fn assert_pane_limit(refused: &Value) {
    assert_eq!(kind(refused), "invalid_params", "{refused}");
    let message = refused["error"]["message"].as_str().unwrap();
    assert!(message.contains("pane limit"), "{refused}");
}

#[test]
fn a_chief_opens_an_agent_a_terminal_and_an_editor_in_its_workspace_and_the_clients_see_who() {
    let rig = Rig::new();
    fs::write(rig.path.join("notes.md"), "# Notes\n").unwrap();
    let mut scene = Scene::new(&rig);

    let agent = scene.open(json!({"mode":"agent","harness":"test-agent","name":"Helper"}));
    let terminal = scene.open(json!({"mode":"terminal","name":"Logs"}));
    let editor = scene.open(json!({"mode":"editor","path":"notes.md"}));
    let opened = [
        (&agent, "agent"),
        (&terminal, "terminal"),
        (&editor, "editor"),
    ];
    // The event every client already draws names the pane, its workspace and the chief.
    let events: Vec<Value> = opened
        .iter()
        .map(|(opened, _)| {
            let pane_id = opened["result"]["paneId"].as_str().expect("a pane id");
            scene
                .human
                .wait_for_notification("pane.created", |event| event["pane"]["paneId"] == pane_id)
        })
        .collect();
    for ((opened, mode), event) in opened.iter().zip(&events) {
        assert_eq!(event["pane"]["mode"], *mode, "{event}");
        assert_eq!(event["pane"]["workspaceId"], scene.workspace);
        assert_eq!(event["actor"]["role"], "chief", "{event}");
        assert_eq!(event["actor"]["paneId"], scene.chief);
        let pane_id = opened["result"]["paneId"].as_str().unwrap();
        assert_eq!(scene.human.pane(pane_id)["workspaceId"], scene.workspace);
    }
    // The agent pane is a plain agent that runs: a worker, not a second chief.
    let helper = agent["result"]["paneId"].as_str().unwrap();
    let view = scene.human.wait_state(helper, "idle");
    assert_eq!(view["name"], "Helper");
    assert_eq!(view["agent"]["role"], "worker", "{view}");
    // The same request again is the same pane, not a second one.
    let before = scene.human.section("panes").len();
    let again = binding_request(
        &mut scene.socket,
        500,
        "agent.pane.open",
        json!({"mode":"editor","path":"notes.md","idempotencyKey":"open-103"}),
    );
    assert_eq!(again["result"], editor["result"], "{again}");
    assert_eq!(scene.human.section("panes").len(), before);
    // A web page is `web.open`'s, which the chief already holds.
    let page = binding_request(
        &mut scene.socket,
        501,
        "web.open",
        json!({"url":"https://example.com","incognito":true,"idempotencyKey":"open-web"}),
    );
    let page = page["result"]["paneId"].as_str().expect("a web pane");
    assert_eq!(scene.human.pane(page)["workspaceId"], scene.workspace);
}

#[test]
fn only_the_chief_of_the_workspace_opens_panes_in_it() {
    let rig = Rig::new();
    let mut scene = Scene::new(&rig);

    // The person has `pane.create`; the method is the chief's.
    let person = scene.human.request(
        "agent.pane.open",
        json!({"mode":"terminal","idempotencyKey":"person-open"}),
    );
    assert_eq!(kind(&person), "forbidden_role", "{person}");

    // A plain agent, even in the same workspace, is refused.
    let (_other, plain) = rig.agent_in_workspace(&scene.workspace);
    let binding = rig.database_probe().agent_binding(&plain).unwrap();
    let (mut socket, welcome) = binding_hello(&rig.path.join("engine.sock"), &binding);
    assert_eq!(welcome["result"]["role"], "agent");
    let refused = binding_request(
        &mut socket,
        2,
        "agent.pane.open",
        json!({"mode":"terminal","idempotencyKey":"plain-open"}),
    );
    assert_eq!(kind(&refused), "forbidden_role", "{refused}");
    let before = scene.human.section("panes");

    // Another workspace is refused, whether the chief names it or not, and so is anything the
    // request does not make sense of.
    let elsewhere = rig.path.join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    let other = scene.human.add_workspace(&elsewhere, "elsewhere-workspace");
    let wrong = scene.open(json!({"mode":"terminal","workspaceId":other}));
    assert_eq!(kind(&wrong), "forbidden_role", "{wrong}");
    for params in [
        json!({"mode":"agent"}),
        json!({"mode":"editor"}),
        json!({"mode":"web","url":"https://example.com"}),
        json!({"mode":"editor","path":"../outside.md"}),
    ] {
        let refused = scene.open(params.clone());
        assert!(refused.get("error").is_some(), "{params}: {refused}");
    }
    // None of it made a pane.
    assert_eq!(scene.human.section("panes"), before);
}

#[test]
fn a_chief_gives_no_agent_full_access_and_no_mode_above_its_own() {
    let rig = Rig::new();
    let mut scene = Scene::new(&rig);
    let before = scene.human.section("panes").len();
    for mode in [
        "bypassPermissions",
        "agent-full-access",
        "allow_all",
        "unknown",
    ] {
        let refused =
            scene.open(json!({"mode":"agent","harness":"test-agent","permissionMode":mode}));
        assert_eq!(kind(&refused), "forbidden_role", "{mode}: {refused}");
    }
    assert_eq!(scene.human.section("panes").len(), before);
}

#[test]
fn a_chief_opens_a_few_panes_a_minute() {
    let rig = Rig::new();
    fs::write(rig.path.join("notes.md"), "# Notes\n").unwrap();
    let mut scene = Scene::new(&rig);
    for number in 0..limits::AGENT_MESSAGES_PER_WINDOW {
        let opened = scene.open(json!({"mode":"editor","path":"notes.md"}));
        assert!(opened["result"]["paneId"].is_string(), "{number}: {opened}");
    }
    let flooded = scene.open(json!({"mode":"editor","path":"notes.md"}));
    assert_eq!(kind(&flooded), "rate_limited", "{flooded}");
    assert!(flooded["error"]["data"]["retryAfterSec"].is_number());
}

#[test]
fn a_chief_adds_no_pane_to_a_workspace_that_is_full() {
    let rig = Rig::new();
    let mut scene = Scene::new(&rig);
    scene.fill_the_workspace(&rig);
    let full = scene.open(json!({"mode":"terminal"}));
    assert_pane_limit(&full);
}

#[test]
fn a_chief_starts_no_harness_in_a_terminal_where_no_mode_ceiling_reaches() {
    let rig = Rig::new();
    let mut scene = Scene::new(&rig);
    let before = scene.human.section("panes");
    // A harness in a terminal runs the person's own CLI in whatever mode its configuration gives.
    let refused = scene.open(json!({"mode":"terminal","harness":"test-agent"}));
    assert_eq!(kind(&refused), "forbidden_role", "{refused}");
    assert_eq!(scene.human.section("panes"), before);
    // It counted nothing: a full window of terminals still opens after the refusal.
    for number in 0..limits::AGENT_MESSAGES_PER_WINDOW {
        let opened = scene.open(json!({"mode":"terminal"}));
        assert!(opened["result"]["paneId"].is_string(), "{number}: {opened}");
    }
}

#[test]
fn a_chief_that_dispatches_tasks_shares_the_few_panes_a_minute_of_opening_them() {
    let rig = Rig::new();
    fs::write(rig.path.join("notes.md"), "# Notes\n").unwrap();
    let mut scene = Scene::new(&rig);
    let opened = limits::AGENT_MESSAGES_PER_WINDOW / 2;
    for number in 0..opened {
        let pane = scene.open(json!({"mode":"editor","path":"notes.md"}));
        assert!(pane["result"]["paneId"].is_string(), "{number}: {pane}");
    }
    for number in opened..limits::AGENT_MESSAGES_PER_WINDOW {
        let task = scene.dispatch();
        assert!(task["result"]["paneId"].is_string(), "{number}: {task}");
    }
    let stored = scene.tasks();
    let flooded = scene.dispatch();
    assert_eq!(kind(&flooded), "rate_limited", "{flooded}");
    assert!(flooded["error"]["data"]["retryAfterSec"].is_number());
    assert_eq!(
        scene.tasks(),
        stored,
        "a refused create stores no task (R24)"
    );
    // Opening is held by the same window.
    let refused = scene.open(json!({"mode":"editor","path":"notes.md"}));
    assert_eq!(kind(&refused), "rate_limited", "{refused}");
}

#[test]
fn a_chief_dispatches_no_task_into_a_workspace_that_is_full() {
    let rig = Rig::new();
    let mut scene = Scene::new(&rig);
    scene.fill_the_workspace(&rig);
    let full = scene.dispatch();
    assert_pane_limit(&full);
    assert_eq!(
        scene.human.section("panes").len(),
        limits::CHIEF_OPEN_PANES_CEILING
    );
    assert_eq!(scene.tasks(), 0, "a refused create stores no task (R24)");
    // The person is not held to the chief's ceiling: their dispatch still opens a pane.
    let task = scene.human.call(
        "task.create",
        json!({"workspaceId":scene.workspace,"title":"Person's","mustNotChange":"Nothing",
            "executor":{"workspaceDefault":false,"harness":"test-agent"},
            "createWorktree":false,"dispatch":true,"idempotencyKey":"person-dispatch"}),
    );
    assert!(task["paneId"].is_string(), "{task}");
}

#[test]
fn a_dispatch_sent_again_by_its_key_is_answered_and_counts_nothing_more() {
    let rig = Rig::new();
    let mut scene = Scene::new(&rig);
    let mut last = Value::Null;
    for number in 0..limits::AGENT_MESSAGES_PER_WINDOW {
        last = scene.dispatch_keyed(&format!("lost-reply-{number}"));
        assert!(last["result"]["paneId"].is_string(), "{number}: {last}");
    }
    let stored = scene.tasks();
    // The reply of the last call was lost, so the client sends it again: the window is spent,
    // and the answer is still the first one (contract 23).
    let again = scene.dispatch_keyed(&format!(
        "lost-reply-{}",
        limits::AGENT_MESSAGES_PER_WINDOW - 1
    ));
    assert_eq!(again["result"], last["result"], "{again}");
    assert_eq!(scene.tasks(), stored, "the repeat stores no second task");
    let flooded = scene.dispatch();
    assert_eq!(kind(&flooded), "rate_limited", "{flooded}");
}

#[test]
fn a_dispatch_the_task_refuses_uses_none_of_the_few_panes_a_minute() {
    let rig = Rig::new();
    let mut scene = Scene::new(&rig);
    let first = scene.dispatch();
    let task = first["result"]["task"]["taskId"]
        .as_str()
        .unwrap()
        .to_owned();
    // The task has an owner now: every dispatch of it is refused before anything is counted.
    for number in 0..limits::AGENT_MESSAGES_PER_WINDOW {
        scene.next += 1;
        let refused = binding_request(
            &mut scene.socket,
            scene.next,
            "task.dispatch",
            json!({"workspaceId":scene.workspace,"taskId":task,
                "preset":{"workspaceDefault":false,"harness":"test-agent"},
                "idempotencyKey":format!("again-{number}")}),
        );
        assert_eq!(kind(&refused), "task_has_owner", "{number}: {refused}");
    }
    // The window holds the first dispatch only: the rest of it is still free.
    for number in 1..limits::AGENT_MESSAGES_PER_WINDOW {
        let next = scene.dispatch();
        assert!(next["result"]["paneId"].is_string(), "{number}: {next}");
    }
    let flooded = scene.dispatch();
    assert_eq!(kind(&flooded), "rate_limited", "{flooded}");
}
