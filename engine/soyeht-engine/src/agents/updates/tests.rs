use super::*;

/// A client shows the line as the event brings it, so the event and the transcript must
/// say the same for each way an agent changes its own configuration.
#[test]
fn a_configuration_change_sends_the_line_it_writes_in_the_transcript() {
    let change = |apply: fn(&mut State, &mut Changes) -> Result<()>| {
        let mut state = crate::test_panes::ready_agent_state();
        let mut changes = Changes::default();
        apply(&mut state, &mut changes).unwrap();
        let [item] = changes.messages.as_slice() else {
            panic!("one transcript line")
        };
        let [(name, event)] = changes.events.as_slice() else {
            panic!("one event")
        };
        assert_eq!(name, event::PANE_UPDATE);
        assert_eq!(event["localId"], json!(item.local_id));
        assert_eq!(event["text"], json!(item.text));
        item.text.clone()
    };
    let configuration = change(|state, changes| {
        let options = state.options.clone();
        update_configuration("p", 1, state, options, changes)
    });
    assert_eq!(configuration, "Agent updated its configuration");
    let mode = change(|state, changes| update_mode("p", 1, state, "plan".into(), changes));
    assert_eq!(mode, "Agent updated its mode");
}

#[test]
fn a_tool_status_the_engine_does_not_know_is_refused_not_stored() {
    let tool = |status| json!({"toolCallId":"t","title":"Read","status":status,"locations":[]});
    assert!(decode_tool(tool("completed")).is_ok());
    let refused = decode_tool(tool("paused")).unwrap_err();
    assert!(
        matches!(&refused, errors::Error::InvalidParams(text) if text == "Invalid tool update"),
        "{refused:?}"
    );
}

#[test]
fn a_replayed_attachment_in_another_message_settles_a_held_continuation_prompt() {
    let store = crate::ports::testing::MemoryStore::default();
    let mut state = crate::test_panes::ready_agent_state();
    state.phase = Phase::Loading;
    let mut continuation = InternalContinuation::default();
    continuation.record_prompt("internal continuation prompt");
    state.internal_continuation = Some(continuation);
    let mut changes = Changes::default();

    let prompt = json!({"type": "text", "text": "internal continuation prompt"});
    update_user(&store, "p", 1, &mut state, prompt, Some("m1"), &mut changes).unwrap();
    let attachment = json!({"type": "image", "mimeType": "image/png", "data": "AAAA"});
    update_user(
        &store,
        "p",
        1,
        &mut state,
        attachment,
        Some("m2"),
        &mut changes,
    )
    .unwrap();
    finish_replayed_user(&store, "p", 1, &mut state, &mut changes).unwrap();

    let [item] = changes.messages.as_slice() else {
        panic!(
            "expected one attachment message, got {:?}",
            changes.messages
        );
    };
    assert_eq!(item.role, TranscriptRole::User);
    assert!(item.text.is_empty());
    assert_eq!(item.attachments.as_ref().map(Vec::len), Some(1));
}

#[test]
fn non_text_assistant_chunks_attach_or_skip_without_failing() {
    let store = crate::ports::testing::MemoryStore::default();
    let mut state = crate::test_panes::ready_agent_state();
    let ctx = Context {
        pane: "p",
        generation: 1,
        timestamp: Some("now"),
    };
    let mut changes = Changes::default();
    let img = json!({"type":"image","mimeType":"image/png","data":"AAAA"});
    let msg = |content| Update::Message {
        thought: false,
        content,
        message_id: Some("m1".into()),
    };
    update_in_parent(&store, &ctx, &mut state, msg(img.clone()), &mut changes).unwrap();
    let skip = msg(json!({"type":"x"}));
    update_in_parent(&store, &ctx, &mut state, skip, &mut changes).unwrap();
    update_in_subagent(
        &store,
        &ctx,
        &mut state,
        "sub",
        msg(img.clone()),
        &mut changes,
    )
    .unwrap();
    let msgs = &changes.messages;
    assert_eq!(msgs.len(), 2);
    assert_eq!(msgs[0].role, TranscriptRole::Assistant);
    assert_eq!(msgs[0].attachments.as_ref().map(Vec::len), Some(1));
    assert_eq!(msgs[1].subagent_id.as_deref(), Some("sub"));
    assert_eq!(msgs[1].attachments.as_ref().map(Vec::len), Some(1));

    let mut changes = Changes::default();
    for content in [
        json!({"type":"text","text":"before"}),
        img,
        json!({"type":"text","text":"after"}),
    ] {
        update_in_parent(&store, &ctx, &mut state, msg(content), &mut changes).unwrap();
    }
    let told: Vec<_> = (changes.messages.iter())
        .map(|item| (item.text.as_str(), item.attachments.is_some()))
        .collect();
    assert_eq!(told.first(), Some(&("before", false)));
    assert_eq!(told[told.len() - 2..], [("", true), ("after", false)]);

    let bad = msg(json!({"type":"text","text":42}));
    assert!(update_in_parent(&store, &ctx, &mut state, bad, &mut changes).is_err());
}
