use super::{
    task_dispatch::{appoint_chief, transcript_contains},
    *,
};

/// A chief that created a task and dispatched it, and the pane the task runs in.
struct ChiefsTask {
    human: Client,
    chief: String,
    workspace: String,
    task: Value,
    worker: String,
    worker_stream: Stream,
    generation: Value,
    attempt: Value,
}

fn chief_with_a_dispatched_task(rig: &mut Rig) -> ChiefsTask {
    let (mut human, chief) = rig.agent();
    let workspace = human.pane(&chief)["workspaceId"]
        .as_str()
        .unwrap()
        .to_owned();
    appoint_chief(rig, &mut human, &chief);
    let binding = rig.database_probe().agent_binding(&chief).unwrap();
    let (mut lead, _) = binding_hello(&rig.path.join("engine.sock"), &binding);
    let created = binding_request(
        &mut lead,
        2,
        "task.create",
        json!({
            "workspaceId":workspace,"title":"Dispatched by the chief",
            "mustNotChange":"Keep the task contract","idempotencyKey":"chief-create"
        }),
    );
    let task = created["result"]["task"].clone();
    let dispatched = binding_request(
        &mut lead,
        3,
        "task.dispatch",
        json!({
            "workspaceId":workspace,"taskId":task["taskId"],
            "preset":{"workspaceDefault":true},"idempotencyKey":"chief-dispatch"
        }),
    );
    let worker = dispatched["result"]["paneId"].as_str().unwrap().to_owned();
    let current = human.wait_state(&worker, "idle");
    let worker_binding = rig.database_probe().agent_binding(&worker).unwrap();
    let (worker_stream, _) = binding_hello(&rig.path.join("engine.sock"), &worker_binding);
    ChiefsTask {
        human,
        chief,
        workspace,
        task,
        worker,
        worker_stream,
        generation: current["generation"].clone(),
        attempt: dispatched["result"]["attempt"].clone(),
    }
}

/// Waits until the chief's transcript holds `needle`: it was told without asking.
fn chief_is_told(human: &mut Client, chief: &str, needle: &str) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let transcript = human.call("pane.transcript", json!({"paneId":chief,"limit":50}));
        if transcript_contains(&transcript, needle) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "the chief was not told {needle}: {transcript}"
        );
        thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_chief_hears_that_a_task_it_created_is_blocked_without_listing_tasks() {
    let mut rig = Rig::new();
    let mut run = chief_with_a_dispatched_task(&mut rig);
    binding_request(
        &mut run.worker_stream,
        4,
        "task.block",
        json!({
            "workspaceId":run.workspace,"taskId":run.task["taskId"],"kind":"missing_information",
            "reason":"Need a decision","paneId":run.worker,
            "sessionGeneration":run.generation,"attempt":run.attempt,
            "idempotencyKey":"worker-block-heard"
        }),
    );
    chief_is_told(
        &mut run.human,
        &run.chief,
        "is blocked (missing_information)",
    );
    // The executor's own words are not in what the chief is told: it reads them with task_show.
    let transcript = run
        .human
        .call("pane.transcript", json!({"paneId":run.chief,"limit":50}));
    assert!(
        !transcript_contains(&transcript, "Need a decision"),
        "{transcript}"
    );
    assert!(
        transcript_contains(&transcript, "task_show"),
        "{transcript}"
    );
}

#[test]
fn a_turn_that_stops_for_a_limit_is_a_comment_on_the_task_and_news_for_the_chief() {
    let mut rig = Rig::new();
    let mut run = chief_with_a_dispatched_task(&mut rig);
    run.human.call(
        "pane.prompt",
        json!({"paneId":run.worker,"text":"stop-at-limit","idempotencyKey":"stop-at-limit"}),
    );

    chief_is_told(
        &mut run.human,
        &run.chief,
        "ended because the model reached its output limit",
    );
    let comments = run.human.call(
        "task.comments",
        json!({"workspaceId":run.workspace,"taskId":run.task["taskId"],"limit":20}),
    );
    assert!(
        comments["items"].as_array().unwrap().iter().any(|comment| {
            comment["author"] == "system"
                && comment["text"].as_str().unwrap().contains("max_tokens")
        }),
        "{comments}"
    );
    let shown = run.human.call(
        "task.show",
        json!({"workspaceId":run.workspace,"taskId":run.task["taskId"]}),
    );
    assert_eq!(shown["task"]["state"], "in_progress");
}
