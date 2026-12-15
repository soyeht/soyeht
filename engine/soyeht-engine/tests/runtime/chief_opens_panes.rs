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
    fn with_harnesses(rig: &Rig) -> Self {
        let scene = Self::new(rig);
        install_harnesses(rig);
        scene
    }

    /// A refused request counted nothing against the chief's rate: a full window of terminals
    /// still opens after it.
    fn assert_nothing_was_counted(&mut self) {
        for number in 0..limits::AGENT_MESSAGES_PER_WINDOW {
            let opened = self.open(json!({"mode":"terminal"}));
            assert!(opened["result"]["paneId"].is_string(), "{number}: {opened}");
        }
    }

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

    fn open(&mut self, mut params: Value) -> Value {
        self.next += 1;
        params["idempotencyKey"] = json!(format!("open-{}", self.next));
        binding_request(&mut self.socket, self.next, "agent.pane.open", params)
    }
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
    let open = scene.human.section("panes").len();
    for number in 0..limits::CHIEF_OPEN_PANES_CEILING - open {
        fs::write(rig.path.join(format!("{number}.md")), "x").unwrap();
        scene.human.call(
            "pane.create",
            json!({"workspaceId":scene.workspace,"mode":"editor","path":format!("{number}.md"),
                "idempotencyKey":format!("fill-{number}")}),
        );
    }
    let full = scene.open(json!({"mode":"terminal"}));
    assert_eq!(kind(&full), "invalid_params", "{full}");
    assert!(
        full["error"]["message"]
            .as_str()
            .unwrap()
            .contains("pane limit"),
        "{full}"
    );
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
    scene.assert_nothing_was_counted();
}

// Any harness of the catalogue (contract 23, section 4): one the person set up, in a mode within
// the chief's own, in the chief's workspace.

/// The chief's own harness beside the ones a chief may be asked to open: three the person will set
/// up, one that asks to sign in, one never started and one whose program is not there.
fn install_harnesses(rig: &Rig) {
    let binary = sibling_binary("soyeht-fake-acp");
    let named = |id: &str, name: &str, extra: &[&str]| {
        let mut args = vec![
            json!("--state-dir"),
            json!(rig.path.join(format!("{id}-state"))),
        ];
        args.extend(extra.iter().map(|argument| json!(argument)));
        json!({"id":id,"name":name,"command":binary,"args":args,"version":"test"})
    };
    let fake = |id: &str, extra: &[&str]| named(id, id, extra);
    let mut chief = fake("test-agent", &["--modes", "config"]);
    chief["args"][1] = json!(rig.path.join("native"));
    rig.write_harnesses(&json!([
        chief,
        fake("second-agent", &["--modes", "config"]),
        fake("restricted-agent", &["--modes", "restricted"]),
        fake("bare-agent", &["--modes", "none"]),
        fake("ranked-agent", &["--modes", "ranked"]),
        named("my-codex", "Codex", &["--modes", "config"]),
        named("my-claude", "Claude Agent", &["--modes", "config"]),
        fake("login-agent", &["--require-login"]),
        fake("fresh-agent", &[]),
        {"id":"missing-agent","name":"Missing","command":rig.path.join("no-such-program"),
            "args":[],"version":"test"}
    ]));
}

impl Scene {
    fn setup_state(&mut self, harness: &str) -> String {
        let list = self.human.call("harness.list", json!({"limit":64}));
        let item = list["items"]
            .as_array()
            .and_then(|items| items.iter().find(|item| item["id"] == harness))
            .expect("the harness is listed");
        item["setupState"].as_str().unwrap_or_default().to_owned()
    }

    /// The person opens a pane on `harness` until the catalogue says `state`, and closes it: the
    /// harness is set up and no agent of it runs.
    fn person_sets_up(&mut self, harness: &str, state: &str) {
        let pane = create_agent_pane(&mut self.human, &json!(self.workspace), harness);
        let deadline = Instant::now() + ASYNC_ASSERTION_TIMEOUT;
        while self.setup_state(harness) != state {
            assert!(Instant::now() < deadline, "{harness} never became {state}");
            thread::sleep(Duration::from_millis(20));
        }
        self.human.call(
            "pane.close",
            json!({"paneId":pane,"idempotencyKey":format!("close-{harness}")}),
        );
        // Closing the pane leaves the harness set up.
        assert_eq!(self.setup_state(harness), state);
    }

    /// The person gives the chief a mode that approves everything, so its ceiling is the highest
    /// a chief can hold, and waits until the chief runs in it.
    fn person_raises_the_chief(&mut self, mode: &str) {
        self.human.call(
            "pane.config.set",
            json!({"paneId":self.chief,"configId":"mode","value":mode,"idempotencyKey":"chief-mode"}),
        );
        let chief = self.chief.clone();
        wait_until("the chief runs in the mode", || {
            current_mode(&mut self.human, &chief) == mode
        });
    }

    fn pane_count(&mut self) -> usize {
        self.human.section("panes").len()
    }
}

#[test]
fn a_chief_opens_an_agent_pane_on_each_harness_the_person_has_set_up() {
    let rig = Rig::new();
    let mut scene = Scene::with_harnesses(&rig);
    scene.person_raises_the_chief("allow_all");
    // `bare-agent` announces no modes: the engine's own are offered, and ranked like any.
    let harnesses = ["second-agent", "restricted-agent", "bare-agent"];
    for harness in harnesses {
        scene.person_sets_up(harness, "ready");
    }
    // No agent of any of them runs: they are not "one already running in the workspace".
    let before = scene.pane_count();
    for (number, harness) in harnesses.into_iter().enumerate() {
        let opened = scene.open(json!({"mode":"agent","harness":harness,"name":harness}));
        let pane = opened["result"]["paneId"]
            .as_str()
            .unwrap_or_else(|| panic!("{opened}"))
            .to_owned();
        // The person sees who opened it, as for any pane the chief opens.
        let event = scene
            .human
            .wait_for_notification("pane.created", |event| event["pane"]["paneId"] == pane);
        assert_eq!(event["actor"]["role"], "chief", "{event}");
        assert_eq!(event["actor"]["paneId"], scene.chief);
        let view = scene.human.wait_state(&pane, "idle");
        assert_eq!(view["agent"]["harness"], harness, "{view}");
        assert_eq!(view["agent"]["role"], "worker", "{view}");
        assert_eq!(view["workspaceId"], scene.workspace);
        // Within the chief's mode, which approves everything: never full access for the worker.
        assert_ne!(
            current_mode(&mut scene.human, &pane),
            "allow_all",
            "{harness}"
        );
        assert_eq!(scene.pane_count(), before + number + 1);
    }
}

#[test]
fn a_chief_opens_no_harness_that_is_not_installed_or_not_ready() {
    let rig = Rig::new();
    let mut scene = Scene::with_harnesses(&rig);
    scene.person_raises_the_chief("allow_all");
    scene.person_sets_up("login-agent", "sign_in");
    assert_eq!(scene.setup_state("fresh-agent"), "not_checked");
    assert_eq!(scene.setup_state("missing-agent"), "not_installed");
    let before = scene.human.section("panes");
    for harness in [
        "login-agent",
        "fresh-agent",
        "missing-agent",
        "registry.never-listed",
    ] {
        let refused = scene.open(json!({"mode":"agent","harness":harness}));
        assert_eq!(
            kind(&refused),
            "harness_unavailable",
            "{harness}: {refused}"
        );
    }
    // Nothing was made, and nothing counted against the chief's rate.
    assert_eq!(scene.human.section("panes"), before);
    scene.assert_nothing_was_counted();
}

#[test]
fn a_chief_in_the_harness_default_opens_another_harness_in_a_mode_of_its_own_rank_or_below() {
    let rig = Rig::new();
    let mut scene = Scene::with_harnesses(&rig);
    scene.person_sets_up("ranked-agent", "ready");
    // Not raised: the chief runs in its harness default, `ask`, a standard mode. The other
    // harness announces a plan mode and the same standard modes; an equal rank counts there.
    let chief = scene.chief.clone();
    assert_eq!(current_mode(&mut scene.human, &chief), "ask");
    for (named, runs) in [
        (None, "ask"),
        (Some("accept_edits"), "accept_edits"),
        (Some("read_only"), "read_only"),
    ] {
        let mut request = json!({"mode":"agent","harness":"ranked-agent"});
        if let Some(mode) = named {
            request["permissionMode"] = json!(mode);
        }
        let opened = scene.open(request);
        let pane = opened["result"]["paneId"]
            .as_str()
            .unwrap_or_else(|| panic!("{named:?}: {opened}"))
            .to_owned();
        scene.human.wait_state(&pane, "idle");
        // The mode the pane asks for is applied once its session is open.
        wait_until("the pane runs in the mode asked for", || {
            current_mode(&mut scene.human, &pane) == runs
        });
    }
}

#[test]
fn a_chief_opens_no_harness_in_full_access_and_the_refusal_names_the_modes_it_may_give() {
    let rig = Rig::new();
    let mut scene = Scene::with_harnesses(&rig);
    scene.person_sets_up("second-agent", "ready");
    scene.person_sets_up("ranked-agent", "ready");
    let before = scene.pane_count();
    // A mode that approves everything is the person's to give, by the name the engine knows.
    for (harness, mode) in [
        ("second-agent", "allow_all"),
        ("ranked-agent", "allow_all"),
        ("second-agent", "bypassPermissions"),
    ] {
        let refused = scene.open(json!({"mode":"agent","harness":harness,"permissionMode":mode}));
        assert_eq!(kind(&refused), "forbidden_role", "{mode}: {refused}");
    }
    let refused =
        scene.open(json!({"mode":"agent","harness":"ranked-agent","permissionMode":"allow_all"}));
    let message = refused["error"]["message"].as_str().unwrap();
    assert!(
        message.contains("Modes you may give: read_only, ask"),
        "{message}"
    );
    assert!(!message.contains("leave permissionMode out"), "{message}");
    // Nothing was made, and the refusals counted nothing against the chief's rate.
    assert_eq!(scene.pane_count(), before);
    scene.assert_nothing_was_counted();
}

#[test]
fn a_chief_opens_no_agent_pane_in_another_workspace_whatever_the_harness() {
    let rig = Rig::new();
    let mut scene = Scene::with_harnesses(&rig);
    scene.person_raises_the_chief("allow_all");
    scene.person_sets_up("second-agent", "ready");
    let elsewhere = rig.path.join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    let other = scene.human.add_workspace(&elsewhere, "elsewhere-workspace");
    let before = scene.human.section("panes");
    let refused = scene.open(json!({"mode":"agent","harness":"second-agent","workspaceId":other}));
    assert_eq!(kind(&refused), "forbidden_role", "{refused}");
    assert_eq!(scene.human.section("panes"), before);
    // The workspace the chief names that is its own opens the pane there.
    let own = scene.workspace.clone();
    let opened = scene.open(json!({"mode":"agent","harness":"second-agent","workspaceId":own}));
    let pane = opened["result"]["paneId"]
        .as_str()
        .unwrap_or_else(|| panic!("{opened}"));
    assert_eq!(scene.human.pane(pane)["workspaceId"], scene.workspace);
}

#[test]
fn a_chief_reads_which_harnesses_are_ready_and_a_plain_agent_cannot() {
    let rig = Rig::new();
    let mut scene = Scene::with_harnesses(&rig);
    scene.person_sets_up("second-agent", "ready");
    // A rescan reads the computer's environment again: the person's to ask, not the chief's.
    let rescan = binding_request(
        &mut scene.socket,
        599,
        "harness.list",
        json!({"rescan":true}),
    );
    assert_eq!(kind(&rescan), "forbidden_role", "{rescan}");
    let listed = binding_request(&mut scene.socket, 600, "harness.list", json!({"limit":64}));
    let items = listed["result"]["items"].as_array().expect("a catalogue");
    let state = |id: &str| {
        let item = items.iter().find(|item| item["id"] == id);
        item.map(|item| item["setupState"].clone())
    };
    assert_eq!(state("second-agent"), Some(json!("ready")), "{listed}");
    assert_eq!(state("missing-agent"), Some(json!("not_installed")));
    let (_other, plain) = rig.agent_in_workspace(&scene.workspace);
    let binding = rig.database_probe().agent_binding(&plain).unwrap();
    let (mut socket, _) = binding_hello(&rig.path.join("engine.sock"), &binding);
    let refused = binding_request(&mut socket, 2, "harness.list", json!({}));
    assert_eq!(kind(&refused), "forbidden_role", "{refused}");
}

#[test]
fn a_chief_names_a_harness_as_people_do_and_a_wrong_name_lists_the_ids() {
    let rig = Rig::new();
    let mut scene = Scene::with_harnesses(&rig);
    scene.person_raises_the_chief("allow_all");
    for harness in ["my-codex", "my-claude"] {
        scene.person_sets_up(harness, "ready");
    }
    for (asked, harness) in [("codex", "my-codex"), ("Claude Code", "my-claude")] {
        let opened = scene.open(json!({"mode":"agent","harness":asked}));
        let pane = opened["result"]["paneId"]
            .as_str()
            .unwrap_or_else(|| panic!("{asked}: {opened}"))
            .to_owned();
        assert_eq!(
            scene.human.wait_state(&pane, "idle")["agent"]["harness"],
            harness
        );
    }
    let before = scene.pane_count();
    let refused = scene.open(json!({"mode":"agent","harness":"gpt"}));
    assert_eq!(kind(&refused), "harness_unavailable", "{refused}");
    let message = refused["error"]["message"].as_str().unwrap();
    assert!(
        message.contains("my-codex") && message.contains("my-claude"),
        "{message}"
    );
    assert_eq!(scene.pane_count(), before);
}

#[test]
fn a_chief_opens_a_second_pane_of_its_own_harness_with_no_mode_and_a_wrong_mode_lists_the_right_ones()
 {
    // "Open a second agent pane named Reviewer, ask it to review calc.py, tell me what it said."
    let rig = Rig::new();
    let mut scene = Scene::new(&rig);
    let opened = scene.open(json!({"mode":"agent","harness":"test-agent","name":"Reviewer"}));
    let pane = opened["result"]["paneId"]
        .as_str()
        .unwrap_or_else(|| panic!("{opened}"))
        .to_owned();
    let view = scene.human.wait_state(&pane, "idle");
    assert_eq!(view["name"], "Reviewer");
    let chief = scene.chief.clone();
    assert_eq!(
        current_mode(&mut scene.human, &pane),
        current_mode(&mut scene.human, &chief)
    );
    // A mode the harness has no name for is refused with the ones to use, so the chief never guesses.
    let before = scene.pane_count();
    let refused =
        scene.open(json!({"mode":"agent","harness":"test-agent","permissionMode":"default"}));
    assert_eq!(kind(&refused), "forbidden_role", "{refused}");
    let message = refused["error"]["message"].as_str().unwrap();
    assert!(message.contains("Modes you may give: ask"), "{message}");
    assert_eq!(scene.pane_count(), before);
    // It gives the reviewer its work by the name it opened it with.
    let sent = binding_request(
        &mut scene.socket,
        700,
        "agent.message",
        json!({"targetName":"Reviewer","text":"Review calc.py for bugs","idempotencyKey":"review"}),
    );
    assert_eq!(sent["result"]["queued"], true, "{sent}");
}
