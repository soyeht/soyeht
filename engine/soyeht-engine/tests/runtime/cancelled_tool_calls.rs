use super::*;

/// The last status the transcript holds for each tool call, by the call's id.
fn statuses(client: &mut Client, pane: &str) -> std::collections::BTreeMap<String, String> {
    transcript_items(client, pane)
        .iter()
        .filter_map(|item| {
            let tool = &item["tool"];
            Some((
                tool["toolCallId"].as_str()?.to_owned(),
                tool["status"].as_str()?.to_owned(),
            ))
        })
        .collect()
}

#[test]
fn a_command_running_when_its_turn_is_cancelled_ends_cancelled_and_never_done() {
    let rig = Rig::new();
    let (mut client, pane) = rig.agent();
    for (on_cancel, outcome) in [
        ("reports-done", "cancelled"),
        ("silent", "cancelled"),
        // The agent dropped the cancel: the command did run to its end.
        ("ran-to-end", "completed"),
    ] {
        client.call(
            "pane.prompt",
            json!({"paneId":pane,"text":format!("long-command:{on_cancel}"),
                "idempotencyKey":on_cancel}),
        );
        wait_until("the command runs", || {
            statuses(&mut client, &pane)
                .get("running")
                .is_some_and(|status| status == "in_progress")
        });
        client.call(
            "pane.cancel",
            json!({"paneId":pane,"idempotencyKey":format!("cancel-{on_cancel}")}),
        );
        client.wait_state(&pane, "idle");
        let ended = statuses(&mut client, &pane);
        assert_eq!(ended["running"], outcome, "{on_cancel}");
        assert_eq!(ended["ended"], "completed", "{on_cancel}");
    }
}
