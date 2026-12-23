//! A request that starts a harness reads the whole program off the Core lock (ADR 0079), and is
//! judged again, with what was read, on what is true when it comes back.

use super::{
    disk_work_off_the_lock::{Gate, others_served_during, panes_of, reply_after_the_others},
    task_dispatch::{chief_of_a_workspace, wait_dispatched},
    *,
};

fn agent_pane(workspace: &str, key: &str) -> Value {
    json!({"workspaceId":workspace,"mode":"agent","harness":"test-agent","idempotencyKey":key})
}

fn switch_to_next(pane: &str) -> Value {
    json!({"paneId":pane,"harness":"next-agent","idempotencyKey":"switch"})
}

fn sign_in(pane: &str) -> Value {
    json!({"paneId":pane,"authMethodId":"login","idempotencyKey":"sign-in"})
}

/// A signed-out agent pane, and its workspace.
fn signed_out_agent(rig: &Rig) -> (Client, String, String) {
    rig.install_fake_harness_with(&["--require-login"]);
    let mut client = rig.client();
    let workspace = client.add_workspace(&rig.path, "signed-out");
    let pane = client.call("pane.create", agent_pane(&workspace, "signed-out-pane"))["paneId"]
        .as_str()
        .unwrap()
        .to_owned();
    wait_until("the agent asks for a sign-in", || {
        client.pane(&pane)["phrase"] == "Sign-in required"
    });
    (client, workspace, pane)
}

/// A task to do in a new workspace, which is returned with it.
fn task_to_do(rig: &Rig, client: &mut Client) -> (String, Value) {
    rig.install_fake_harness_with(&[]);
    let workspace = client.add_workspace(&rig.path, "tasks");
    let task = client.call(
        "task.create",
        json!({"workspaceId":workspace,"title":"Build it","mustNotChange":"Keep the boundary",
            "idempotencyKey":"the-task"}),
    );
    (workspace, task["task"]["taskId"].clone())
}

fn dispatch(workspace: &str, task: &Value, key: &str) -> Value {
    json!({"workspaceId":workspace,"taskId":task,"idempotencyKey":key,
        "preset":{"workspaceDefault":false,"harness":"test-agent"}})
}

/// How many panes ever got the folder of a session.
fn session_folders(rig: &Rig) -> usize {
    fs::read_dir(rig.path.join("sessions")).map_or(0, Iterator::count)
}

fn refusal(reply: &Value) -> &str {
    reply["error"]["data"]["kind"].as_str().unwrap_or_default()
}

#[test]
fn starting_an_agent_holds_back_nobody_else() {
    let rig = Rig::new();
    rig.install_fake_harness_with(&[]);
    let mut asker = rig.client();
    let workspace = asker.add_workspace(&rig.path, "agent");

    let params = agent_pane(&workspace, "agent-pane");
    let reply = reply_after_the_others(&rig, &mut asker, "pane.create", params);

    let pane = reply["result"]["paneId"].as_str().expect("a pane");
    asker.wait_state(pane, "idle");
}

#[test]
fn switching_the_harness_holds_back_nobody_else() {
    let rig = Rig::new();
    let (mut asker, pane) = rig.agent();
    rig.install_switch_harnesses();

    let params = switch_to_next(&pane);
    let reply = reply_after_the_others(&rig, &mut asker, "pane.harness.switch", params);

    assert!(reply["error"].is_null(), "{reply}");
    assert_eq!(asker.pane(&pane)["agent"]["harness"], "next-agent");
}

#[test]
fn starting_a_sign_in_holds_back_nobody_else() {
    let rig = Rig::new();
    let (mut asker, _, pane) = signed_out_agent(&rig);

    let reply = reply_after_the_others(&rig, &mut asker, "pane.auth.start", sign_in(&pane));

    let terminal = reply["result"]["terminalPaneId"].as_str();
    assert_eq!(
        asker.pane(terminal.expect("a terminal"))["mode"],
        "terminal"
    );
}

#[test]
fn an_agent_a_chief_opens_holds_back_nobody_else() {
    let rig = Rig::new();
    let (mut human, _, workspace, mut chief) = chief_of_a_workspace(&rig);
    let panes = panes_of(&mut human, &workspace).len();

    let opening = others_served_during(&rig, "agent.pane.open", || {
        thread::spawn(move || {
            let params = json!({"mode":"agent","harness":"test-agent","idempotencyKey":"open"});
            binding_request(&mut chief, 100, "agent.pane.open", params)
        })
    });

    let reply = opening.join().unwrap();
    let pane = reply["result"]["paneId"].as_str().expect("a pane");
    human.wait_state(pane, "idle");
    assert_eq!(panes_of(&mut human, &workspace).len(), panes + 1);
}

#[test]
fn assigning_an_avatar_holds_back_nobody_else() {
    let rig = Rig::new();
    rig.install_fake_harness_with(&[]);
    let mut asker = rig.client();
    let workspace = asker.add_workspace(&rig.path, "with-avatar");
    let avatar = create_avatar(&mut asker);

    let params = json!({"workspaceId":workspace,"avatarId":avatar,"harness":"test-agent",
        "baseRevision":"0","idempotencyKey":"assign"});
    let reply = reply_after_the_others(&rig, &mut asker, "avatar.assign", params);

    let pane = reply["result"]["paneId"].as_str().expect("a pane");
    asker.wait_state(pane, "idle");
}

#[test]
fn a_repeated_agent_request_makes_one_pane() {
    let rig = Rig::new();
    rig.install_fake_harness_with(&[]);
    let (mut first, mut second) = (rig.client(), rig.client());
    let workspace = first.add_workspace(&rig.path, "repeated");

    let gate = Gate::close(&rig, "pane.create");
    let requests = [&mut first, &mut second]
        .map(|client| client.send("pane.create", agent_pane(&workspace, "same-key")));
    gate.wait_for(2);
    drop(gate);

    let replies = [first.wait(requests[0]), second.wait(requests[1])];
    assert!(replies[0]["result"]["paneId"].is_string(), "{replies:?}");
    assert_eq!(replies[0]["result"], replies[1]["result"]);
    assert_eq!(panes_of(&mut first, &workspace).len(), 1);
    assert_eq!(session_folders(&rig), 1);
}

#[test]
fn a_workspace_closed_meanwhile_gets_no_agent() {
    let rig = Rig::new();
    rig.install_fake_harness_with(&[]);
    let (mut asker, mut other) = (rig.client(), rig.client());
    let workspace = asker.add_workspace(&rig.path, "closing");

    let gate = Gate::close(&rig, "pane.create");
    let request = asker.send("pane.create", agent_pane(&workspace, "late-pane"));
    gate.wait_for(1);
    other.call(
        "workspace.close",
        json!({"workspaceId":workspace,"idempotencyKey":"close"}),
    );
    drop(gate);

    let reply = asker.wait(request);
    assert_eq!(refusal(&reply), "not_found", "{reply}");
    assert!(panes_of(&mut other, &workspace).is_empty());
    assert_eq!(session_folders(&rig), 0);
}

/// Holds the request of `method` of `asker`, closes `pane` meanwhile, and returns the reply.
fn reply_after_closing(
    rig: &Rig,
    asker: &mut Client,
    pane: &str,
    method: &str,
    params: Value,
) -> Value {
    let gate = Gate::close(rig, method);
    let request = asker.send(method, params);
    gate.wait_for(1);
    rig.client().call(
        "pane.close",
        json!({"paneId":pane,"idempotencyKey":"close-agent"}),
    );
    drop(gate);
    asker.wait(request)
}

#[test]
fn a_pane_closed_meanwhile_does_not_switch() {
    let rig = Rig::new();
    let (mut asker, pane) = rig.agent();
    rig.install_switch_harnesses();

    let params = switch_to_next(&pane);
    let reply = reply_after_closing(&rig, &mut asker, &pane, "pane.harness.switch", params);

    assert!(reply["error"].is_object(), "{reply}");
    assert!(!rig.path.join("next-native").exists(), "the harness ran");
}

#[test]
fn a_pane_closed_meanwhile_gets_no_sign_in_terminal() {
    let rig = Rig::new();
    let (mut asker, workspace, pane) = signed_out_agent(&rig);

    let params = sign_in(&pane);
    let reply = reply_after_closing(&rig, &mut asker, &pane, "pane.auth.start", params);

    assert!(reply["error"].is_object(), "{reply}");
    assert!(panes_of(&mut asker, &workspace).is_empty(), "a terminal");
}

#[test]
fn dispatching_a_task_holds_back_nobody_else() {
    let rig = Rig::new();
    let mut asker = rig.client();
    let (workspace, task) = task_to_do(&rig, &mut asker);

    let params = dispatch(&workspace, &task, "dispatch");
    let reply = reply_after_the_others(&rig, &mut asker, "task.dispatch", params);

    let pane = reply["result"]["paneId"].as_str().expect("a pane");
    wait_dispatched(&mut asker, &workspace, &task, pane);
}

/// The pane that takes a task with `task.next` starts again for it.
#[test]
fn restarting_a_pane_for_the_task_it_took_holds_back_nobody_else() {
    let rig = Rig::new();
    let mut client = rig.client();
    let (workspace, task) = task_to_do(&rig, &mut client);
    let (mut client, pane) = rig.open_agent(client, &json!(workspace));
    let before = client.pane(&pane)["generation"].as_u64();

    others_served_during(&rig, "task.next", || {
        client.call(
            "pane.prompt",
            json!({"paneId":pane,"text":"task-claim","idempotencyKey":"claim"}),
        )
    });

    let shown = wait_dispatched(&mut client, &workspace, &task, &pane);
    assert_eq!(shown["task"]["ownerPaneId"], pane.as_str(), "{shown}");
    wait_until("the pane starts again for its task", || {
        let current = client.pane(&pane);
        current["name"] == "Build it" && current["generation"].as_u64() > before
    });
}

/// Three dispatches of one task whose harness is read at the same time, two of them the same
/// request: one of the two requests gets the task, and the other finds it taken.
#[test]
fn a_task_taken_meanwhile_is_dispatched_once() {
    let rig = Rig::new();
    let mut clients = [rig.client(), rig.client(), rig.client()];
    let (workspace, task) = task_to_do(&rig, &mut clients[0]);

    let gate = Gate::close(&rig, "task.dispatch");
    let requests = [0, 1, 2].map(|client| {
        let key = ["same", "same", "another"][client];
        clients[client].send("task.dispatch", dispatch(&workspace, &task, key))
    });
    gate.wait_for(3);
    drop(gate);
    let replies = [0, 1, 2].map(|client| clients[client].wait(requests[client]));

    assert_eq!(replies[0]["result"], replies[1]["result"], "{replies:?}");
    let (won, lost) = if replies[2]["error"].is_null() {
        (&replies[2], &replies[0])
    } else {
        (&replies[0], &replies[2])
    };
    assert_eq!(refusal(lost), "task_has_owner", "{lost}");
    let pane = won["result"]["paneId"].as_str().expect("a pane");
    let shown = wait_dispatched(&mut clients[0], &workspace, &task, pane);
    assert_eq!(shown["attempts"].as_array().unwrap().len(), 1, "{shown}");
    assert_eq!(panes_of(&mut clients[0], &workspace).len(), 1);
    assert_eq!(session_folders(&rig), 1);
}
