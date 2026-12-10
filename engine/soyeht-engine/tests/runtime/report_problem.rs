use super::*;

#[test]
fn an_agent_with_no_task_tells_the_person_what_looks_broken_and_its_words_are_not_logged() {
    let mut lifecycle = TaskLifecycleRig::new();
    let secret_path = "/Users/someone/private/notes.txt";
    let reply = binding_request(
        &mut lifecycle.executor,
        90,
        "agent.report_problem",
        json!({
            "kind": "tool_failed",
            "text": format!("task_complete keeps failing while it reads {secret_path}"),
            "idempotencyKey": "report-1",
        }),
    );

    assert_eq!(
        reply["result"]["message"]
            .as_str()
            .map(|text| text.starts_with("Recorded")),
        Some(true),
        "{reply}"
    );
    let attention = lifecycle.human.section("attention");
    assert_eq!(attention.len(), 1, "{attention:?}");
    let message = attention[0]["message"].as_str().unwrap();
    assert!(
        message.contains("(tool_failed)") && message.contains(secret_path),
        "{message}"
    );
    assert_eq!(attention[0]["attentionId"], reply["result"]["attentionId"]);
    assert_eq!(
        attention[0]["attentionId"],
        format!("problem:{}", lifecycle.pane)
    );
    assert_eq!(attention[0]["paneId"], lifecycle.pane);

    // The same request again is the same report.
    let again = binding_request(
        &mut lifecycle.executor,
        91,
        "agent.report_problem",
        json!({"kind":"tool_failed","text":format!("task_complete keeps failing while it reads {secret_path}"),"idempotencyKey":"report-1"}),
    );
    assert_eq!(
        again["result"]["attentionId"],
        reply["result"]["attentionId"]
    );
    assert_eq!(lifecycle.human.section("attention").len(), 1);

    let log = fs::read_to_string(lifecycle.rig.path.join("engine.log")).unwrap_or_default();
    assert!(
        log.contains("engine.agent_problem_reported") || log.is_empty(),
        "{log}"
    );
    assert!(
        !log.contains(secret_path),
        "the words of a report are not logged"
    );
}

#[test]
fn a_report_needs_a_known_kind() {
    let mut lifecycle = TaskLifecycleRig::new();
    let refused = binding_request(
        &mut lifecycle.executor,
        92,
        "agent.report_problem",
        json!({"kind":"mood","text":"x","idempotencyKey":"report-bad-kind"}),
    );
    assert!(refused.get("error").is_some(), "{refused}");
    assert!(lifecycle.human.section("attention").is_empty());
}

#[test]
fn reports_replace_each_other_stay_within_the_store_and_are_rate_limited() {
    let mut lifecycle = TaskLifecycleRig::new();
    let report = |lifecycle: &mut TaskLifecycleRig, number: u64, text: String| {
        binding_request(
            &mut lifecycle.executor,
            100 + number,
            "agent.report_problem",
            json!({"kind":"other","text":text,"idempotencyKey":format!("flood-{number}")}),
        )
    };
    // A report far longer than the store allows is cut to what it allows and still recorded.
    let long = report(&mut lifecycle, 0, "x".repeat(20_000));
    assert!(long["result"]["attentionId"].is_string(), "{long}");
    let first = lifecycle.human.section("attention");
    assert_eq!(first.len(), 1);
    let shown = first[0]["message"].as_str().unwrap();
    assert!(
        shown.len() <= soyeht_protocol::limits::ATTENTION_MESSAGE_BYTES,
        "{}",
        shown.len()
    );
    // Each report of the pane replaces its item: the inbox keeps one, however many came.
    for number in 1..soyeht_protocol::limits::AGENT_MESSAGES_PER_WINDOW as u64 {
        let reply = report(&mut lifecycle, number, format!("report {number}"));
        assert!(reply["result"]["attentionId"].is_string(), "{reply}");
    }
    let items = lifecycle.human.section("attention");
    assert_eq!(items.len(), 1, "{items:?}");
    assert!(items[0]["message"].as_str().unwrap().contains("report 5"));
    // The next in the window is refused with the time to wait, as a message to a pane is.
    let refused = report(&mut lifecycle, 99, "one more".into());
    assert_eq!(
        refused["error"]["data"]["kind"], "rate_limited",
        "{refused}"
    );
    assert!(
        refused["error"]["data"]["retryAfterSec"].is_number(),
        "{refused}"
    );
}
