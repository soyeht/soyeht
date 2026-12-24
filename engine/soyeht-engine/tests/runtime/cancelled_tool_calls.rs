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

#[test]
fn a_cancelled_command_stays_cancelled_when_the_session_is_loaded_again() {
    let mut rig = Rig::new();
    let (mut client, pane) = rig.agent();
    client.call(
        "pane.prompt",
        json!({"paneId":pane,"text":"long-command:reports-done","idempotencyKey":"stopped"}),
    );
    wait_until("the command runs", || {
        statuses(&mut client, &pane)
            .get("running")
            .is_some_and(|status| status == "in_progress")
    });
    client.call(
        "pane.cancel",
        json!({"paneId":pane,"idempotencyKey":"stop"}),
    );
    client.wait_state(&pane, "idle");
    let before = running_item(&mut client, &pane);
    drop(client);
    rig.kill_engine();
    rig.restart_ptyd();
    rig.start();
    let mut client = rig.client();
    // The load publishes its replay in the stored transcript's place, under new message ids.
    wait_until("the replay is published", || {
        running_item(&mut client, &pane) != before
    });
    let replayed = statuses(&mut client, &pane);
    assert_eq!(replayed["running"], "cancelled");
    assert_eq!(replayed["ended"], "completed");
}

/// The id of the transcript message that holds the call `running`.
fn running_item(client: &mut Client, pane: &str) -> Option<String> {
    transcript_items(client, pane)
        .iter()
        .find(|item| item["tool"]["toolCallId"] == "running")
        .and_then(|item| item["localId"].as_str().map(str::to_owned))
}
