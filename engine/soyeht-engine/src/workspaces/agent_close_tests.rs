use crate::{
    agents::state::Phase,
    ports::StorePort,
    test_panes::{Answering, core_with_agent, human_client, insert_agent_pane},
    test_paths::remove_after,
};
use serde_json::json;
use soyeht_protocol::{AttentionItem, event, method};
use soyeht_ptyd::wire::{Request, Response, Spawn};
use std::sync::{Arc, Mutex};

fn record_closes(core: &mut crate::core::Core) -> Arc<Mutex<Vec<String>>> {
    let closed = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&closed);
    core.link_supervisor(Box::new(Answering(move |req| {
        if let Request::Close { instance_id } = req {
            seen.lock().unwrap().push(instance_id);
        }
        Ok(Response::Ok)
    })));
    core.background = crate::offload::Background::inline();
    closed
}

fn client(core: &mut crate::core::Core) -> String {
    let (conn, _rx) = human_client(core);
    core.clients.get_mut(&conn).unwrap().scope = "local:test".into();
    conn
}

#[test]
fn closing_workspace_runs_agent_close_effects_and_closes_child_processes() {
    let (mut core, root) = core_with_agent(&[]);
    let closed_instances = record_closes(&mut core);
    let conn = client(&mut core);

    let pane = core.panes.get_mut("agent").unwrap();
    pane.stored.instance_id = Some("agent-proc".into());
    pane.stored.supervisor_id = Some("sup-1".into());
    let workspace_id = pane.stored.pane.workspace_id.clone();
    let generation = pane.stored.pane.generation;
    let agent = core.agents.get_mut("agent").unwrap();
    agent.state.phase = Phase::Ready;
    agent
        .state
        .held_updates
        .push(json!({"sessionUpdate": "test"}));
    agent.state.open_messages.insert("message".into(), 1);
    let spawn: Spawn = serde_json::from_value(json!({
        "instance_key": "child-key", "generation": generation, "kind": "pty",
        "cwd": "/tmp", "argv": ["sh"], "env": {}, "cols": 80, "rows": 24
    }))
    .unwrap();
    agent.state.terminals.insert(
        "term-1".into(),
        crate::agents::terminals::Terminal {
            instance_id: Some("child-proc".into()),
            supervisor_id: Some("sup-1".into()),
            spawn,
            bytes: String::new(),
            from: 0,
            next: 0,
            limit: 1024,
            truncated: false,
            exit_code: None,
            message_seq: None,
        },
    );

    let before = core.store.replay(0).unwrap().0;
    let params = json!({"workspaceId": workspace_id, "idempotencyKey": "close-workspace-agents"});
    core.workspace_edit(&conn, method::WORKSPACE_CLOSE, &params)
        .unwrap();
    core.flush_later();
    assert!(
        core.store
            .replay(before)
            .unwrap()
            .1
            .iter()
            .all(|e| e.method != event::ATTENTION_CHANGED)
    );
    let closed_agent = &core.agents.get("agent").unwrap().state;
    assert_eq!(closed_agent.phase, Phase::Faulted);
    assert!(closed_agent.open_messages.is_empty() && closed_agent.held_updates.is_empty());
    let closed = closed_instances.lock().unwrap();
    assert!(
        closed.contains(&"agent-proc".to_owned()) && closed.contains(&"child-proc".to_owned()),
        "{closed:?}"
    );
    remove_after(core, root);
}

#[test]
fn failed_workspace_close_preserves_workspace_roots() {
    let (mut core, root) = core_with_agent(&[]);
    let conn = client(&mut core);
    let ws = core.panes["agent"].stored.pane.workspace_id.clone();
    core.workspace_roots.insert(ws.clone(), root.clone());
    // Missing idempotency row causes `persist_completion` to fail inside `mutate`.
    core.agents.get_mut("agent").unwrap().state.operation_user =
        Some(crate::agents::pending::UserOperation {
            scope: "missing".into(),
            key: "missing".into(),
        });
    let params = json!({"workspaceId": ws, "idempotencyKey": "close-workspace-fail"});
    assert!(
        core.workspace_edit(&conn, method::WORKSPACE_CLOSE, &params)
            .is_err()
    );
    assert!(core.workspace_roots.contains_key(&ws));
    remove_after(core, root);
}

#[test]
fn workspace_close_aborts_switch_emits_one_attention_and_flushes_output() {
    let (mut core, root) = core_with_agent(&[]);
    let closed_instances = record_closes(&mut core);
    let conn = client(&mut core);
    let ws = core.panes["agent"].stored.pane.workspace_id.clone();
    insert_agent_pane(&mut core, &root, "agent-2", &ws);
    core.panes.get_mut("agent").unwrap().stored.instance_id = Some("old-proc".into());
    crate::agents::switching::tests::arm_switch_with_candidate(&mut core, "candidate-proc");
    core.panes
        .get_mut("agent")
        .unwrap()
        .screen
        .append_data_deferred(0, b"final-bytes".to_vec())
        .unwrap();
    StorePort::mutate(&mut core.store, "test", "att", "att", |tx| {
        for pane in ["agent", "agent-2"] {
            let item = AttentionItem {
                attention_id: format!("att-{pane}"),
                pane_id: pane.into(),
                request_id: None,
                message: "help".into(),
                created_at: "2026-01-01T00:00:00Z".into(),
            };
            soyeht_store::agents::save_attention(tx, &ws, &item)?;
        }
        Ok((json!({}), Vec::new()))
    })
    .unwrap();
    let before = core.store.replay(0).unwrap().0;
    let params = json!({"workspaceId": ws, "idempotencyKey": "close-workspace-switch"});
    core.workspace_edit(&conn, method::WORKSPACE_CLOSE, &params)
        .unwrap();
    core.flush_later();
    let attention_events: Vec<_> = core
        .store
        .replay(before)
        .unwrap()
        .1
        .into_iter()
        .filter(|e| e.method == event::ATTENTION_CHANGED)
        .collect();
    assert_eq!(attention_events.len(), 1, "{attention_events:?}");
    assert_eq!(attention_events[0].params["items"], json!([]));
    assert!(
        closed_instances
            .lock()
            .unwrap()
            .contains(&"old-proc".to_owned())
    );
    // The ledger ends the candidate, also when the engine stops right after the commit.
    let retired = &core.agents.get("agent").unwrap().state.retired_processes;
    assert_eq!(retired.len(), 1);
    assert_eq!(retired[0].instance_id, "candidate-proc");
    let reopened = crate::screen::Screen::open(&root.join("sessions").join("agent"), true).unwrap();
    assert_eq!(reopened.next_offset(), b"final-bytes".len() as u64);
    remove_after(core, root);
}

#[test]
fn closing_one_agent_pane_releases_in_use_resources_and_closes_once() {
    let (mut core, root) = core_with_agent(&[]);
    let closed_instances = record_closes(&mut core);
    let conn = client(&mut core);
    core.clients.get_mut(&conn).unwrap().signed_ui = true;
    let ws = core.panes["agent"].stored.pane.workspace_id.clone();
    insert_agent_pane(&mut core, &root, "unrecorded", &ws);
    core.panes.get_mut("agent").unwrap().stored.instance_id = Some("agent-proc".into());
    for (i, pane) in ["agent", "unrecorded"].iter().enumerate() {
        let req = json!({"jsonrpc":"2.0","id":i + 1,"method":method::PANE_EXPERIMENT_SET,
            "params":{"paneId":pane,"on":true,"idempotencyKey":format!("cap-{i}")}});
        core.dispatch_inline(&conn, req).unwrap();
        let params = json!({"paneId":pane,"idempotencyKey":format!("close-{pane}")});
        core.pane_edit(&conn, method::PANE_CLOSE, &params).unwrap();
        assert!(!core.agent_captures.contains_key(*pane));
    }
    core.flush_later();
    let closed = closed_instances.lock().unwrap();
    assert_eq!(closed.iter().filter(|id| *id == "agent-proc").count(), 1);
    drop(closed);
    remove_after(core, root);
}
