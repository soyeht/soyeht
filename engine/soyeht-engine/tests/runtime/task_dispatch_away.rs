//! Dispatches made while the engine has no link to the process supervisor. They use nothing of one
//! system (the rig's test agent is a program, not a script), so they run on Windows too.

use super::{task_dispatch::wait_dispatched, *};

/// An engine whose supervisor is away, and the answer of a task dispatched into it: its worktree
/// is made, and its pane waits for the link.
fn dispatched_while_away() -> (Rig, Client, String, Value) {
    let mut rig = Rig::new();
    rig.install_fake_harness("config");
    rig.kill_engine();
    rig.ptyd.kill().unwrap();
    rig.ptyd.wait().unwrap();
    rig.start();
    let mut client = rig.client();
    let workspace = create_workspace(&mut client, "Away", &rig.path, "away-workspace");
    let dispatched = client.call(
        "task.create",
        json!({
            "workspaceId":workspace,"title":"Away","mustNotChange":"Start once",
            "executor":{"workspaceDefault":false,"harness":"test-agent"},
            "createWorktree":true,"dispatch":true,"idempotencyKey":"away-dispatch"
        }),
    );
    assert!(!client.agent_started(dispatched["paneId"].as_str().unwrap()));
    (rig, client, workspace, dispatched)
}

#[test]
fn a_dispatch_made_while_the_supervisor_is_away_starts_when_it_returns() {
    let (mut rig, mut client, workspace, dispatched) = dispatched_while_away();
    let pane = dispatched["paneId"].as_str().unwrap();

    rig.restart_ptyd();
    let task_id = &dispatched["task"]["taskId"];
    let shown = wait_dispatched(&mut client, &workspace, task_id, pane);
    assert_eq!(shown["attempts"].as_array().unwrap().len(), 1);
    assert_eq!(client.pane(pane)["cwd"], shown["task"]["worktree"]["path"]);
}

#[test]
fn a_task_taken_back_while_the_supervisor_is_away_stays_on_the_board_when_it_returns() {
    let (mut rig, mut client, workspace, dispatched) = dispatched_while_away();
    let pane = dispatched["paneId"].as_str().unwrap();
    let shown = json!({"workspaceId":workspace,"taskId":dispatched["task"]["taskId"]});
    let mut back = shown.clone();
    back["state"] = json!("todo");
    back["reason"] = json!("Not now");
    back["idempotencyKey"] = json!("away-back");
    let back = client.call("task.move", back)["task"].clone();
    assert!(back["ownerPaneId"].is_null(), "{back}");

    rig.restart_ptyd();
    eventually("the open pane did not start", || {
        if client.agent_started(pane) {
            Ok(())
        } else {
            Err(client.pane(pane).to_string())
        }
    });
    // The pane is an ordinary one: it has no prompt, and the task is as the person left it.
    let transcript = client.call("pane.transcript", json!({"paneId":pane}));
    assert_eq!(transcript["items"], json!([]), "{transcript}");
    assert_eq!(client.call("task.show", shown)["task"], back);
}
