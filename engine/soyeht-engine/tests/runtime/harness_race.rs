use super::*;

#[cfg(unix)]
#[test]
fn a_race_starts_each_harness_in_its_own_worktree_and_keeping_one_leaves_it_running() {
    let rig = Rig::new();
    rig.install_fake_harness("config");
    let mut client = rig.client();
    let workspace = create_workspace(&mut client, "Race", &rig.path, "race-workspace");
    let started: Vec<Value> = ["one", "two"]
        .iter()
        .map(|name| {
            client.call(
                "task.create",
                json!({
                    "workspaceId":workspace,"title":format!("race: fix it \u{b7} {name}"),
                    "description":"Fix it","mustNotChange":"Nothing outside the prompt",
                    "executor":{"workspaceDefault":false,"harness":"test-agent"},
                    "createWorktree":true,"dispatch":true,"raceId":"race-1",
                    "idempotencyKey":format!("race-{name}")
                }),
            )
        })
        .collect();
    let panes: Vec<&str> = started
        .iter()
        .map(|result| result["paneId"].as_str().unwrap())
        .collect();
    assert_ne!(panes[0], panes[1]);
    for (result, pane) in started.iter().zip(&panes) {
        assert_eq!(result["task"]["raceId"], "race-1", "{result}");
        assert_eq!(result["task"]["ownerPaneId"], *pane);
    }
    let worktrees = eventually("both worktrees were not prepared", || {
        let paths: Vec<Value> = started
            .iter()
            .map(|result| {
                client.call(
                    "task.show",
                    json!({"workspaceId":workspace,"taskId":result["task"]["taskId"]}),
                )["task"]["worktree"]["path"]
                    .clone()
            })
            .collect();
        if paths.iter().all(Value::is_string) && paths[0] != paths[1] {
            Ok(paths)
        } else {
            Err(format!("{paths:?}"))
        }
    });
    assert_eq!(worktrees.len(), 2);

    // Keeping the first: the other task is cancelled and its pane closed; the kept one goes on.
    let loser = &started[1]["task"];
    let moved = client.call(
        "task.move",
        json!({"workspaceId":workspace,"taskId":loser["taskId"],"state":"cancelled",
               "reason":"Another harness was kept.","idempotencyKey":"race-cancel"}),
    );
    assert_eq!(moved["task"]["state"], "cancelled", "{moved}");
    assert_eq!(moved["task"]["raceId"], "race-1");
    client.call(
        "pane.close",
        json!({"paneId":panes[1],"idempotencyKey":"race-close"}),
    );
    let kept = client.call(
        "task.show",
        json!({"workspaceId":workspace,"taskId":started[0]["task"]["taskId"]}),
    );
    assert_eq!(kept["task"]["state"], "in_progress", "{kept}");
    assert_eq!(kept["task"]["ownerPaneId"], panes[0]);
}

#[cfg(unix)]
#[test]
fn closing_a_race_pane_by_hand_takes_its_task_out_of_the_race() {
    let rig = Rig::new();
    rig.install_fake_harness("config");
    let mut client = rig.client();
    let workspace = create_workspace(&mut client, "Race", &rig.path, "race-workspace");
    let started = client.call(
        "task.create",
        json!({
            "workspaceId":workspace,"title":"race: by hand","mustNotChange":"Nothing",
            "executor":{"workspaceDefault":false,"harness":"test-agent"},
            "createWorktree":false,"dispatch":true,"raceId":"race-1","idempotencyKey":"by-hand"
        }),
    );
    assert_eq!(started["task"]["raceId"], "race-1");
    let pane = started["paneId"].as_str().unwrap();
    client.call(
        "pane.close",
        json!({"paneId":pane,"idempotencyKey":"by-hand-close"}),
    );
    let shown = client.call(
        "task.show",
        json!({"workspaceId":workspace,"taskId":started["task"]["taskId"]}),
    );
    // It is back on the board, and an agent that claims it later is not in a race.
    assert_eq!(shown["task"]["state"], "todo", "{shown}");
    assert!(shown["task"]["raceId"].is_null(), "{shown}");
}
