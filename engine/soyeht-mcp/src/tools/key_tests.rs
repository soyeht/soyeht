use super::{Service, TOOLS, TaskContext, mutating};
use crate::{Error, Result, engine::EnginePort};
use serde_json::{Value, json};
use soyeht_protocol::Role;
use std::collections::VecDeque;

/// A tool sends an idempotency key exactly when its method takes one.
#[test]
fn every_tool_idempotency_key_matches_protocol_schema() {
    let schema: Value = serde_json::from_str(soyeht_protocol::SCHEMA).unwrap();
    for tool in TOOLS {
        let mut params = &schema["x-methods"][tool.method]["params"];
        if let Some(reference) = params.get("$ref").and_then(Value::as_str) {
            let name = reference.strip_prefix("#/$defs/").unwrap();
            params = &schema["$defs"][name];
        }
        let takes_key = params["properties"]
            .as_object()
            .is_some_and(|props| props.contains_key("idempotencyKey"));
        assert_eq!(
            mutating(tool.method),
            takes_key,
            "{} ({})",
            tool.name,
            tool.method
        );
    }
}

struct ReplyEngine {
    calls: Vec<(String, Value)>,
    replies: VecDeque<Result<Value>>,
}

impl EnginePort for ReplyEngine {
    fn role(&self) -> &Role {
        &Role::Agent
    }

    fn request(&mut self, method: &str, params: Value) -> Result<Value> {
        self.calls.push((method.into(), params));
        self.replies
            .pop_front()
            .unwrap_or_else(|| Ok(json!({"empty": true, "willRestartSession": false})))
    }
}

#[test]
fn unanswered_task_next_reuses_its_key_until_answered_and_recovers_task_context() {
    let remote = || {
        let error = json!({"code": -32010, "message": "stale", "data": {"kind": "stale_attempt"}});
        Err(Error::Remote(serde_json::from_value(error).unwrap()))
    };
    let claimed = json!({
        "empty": false,
        "willRestartSession": false,
        "task": {"taskId": "WS-9", "currentAttempt": 2}
    });
    let engine = ReplyEngine {
        calls: Vec::new(),
        replies: VecDeque::from([
            Err(Error::TimedOut),
            Err(Error::UnexpectedFrame),
            Ok(claimed),
            Ok(json!({"task": {"taskId": "WS-9"}})),
            Ok(json!({"task": {"taskId": "WS-9", "state": "todo"}})),
            remote(),
            Ok(json!({"empty": true, "willRestartSession": false})),
        ]),
    };
    let mut service = Service::new(
        engine,
        TaskContext {
            workspace_id: "ws".into(),
            pane_id: "pane-1".into(),
            session_generation: 2,
            task_id: None,
            attempt: None,
        },
    );

    assert!(matches!(
        service.call("task_next", json!({})),
        Err(Error::TimedOut)
    ));
    assert!(matches!(
        service.call("task_show", json!({})),
        Err(Error::TaskContextRequired("task_show"))
    ));
    assert!(matches!(
        service.call("task_next", json!({})),
        Err(Error::UnexpectedFrame)
    ));
    service.call("task_next", json!({})).unwrap();
    service.call("task_show", json!({})).unwrap();
    service.call("task_release", json!({})).unwrap();
    assert!(matches!(
        service.call("task_next", json!({})),
        Err(Error::Remote(_))
    ));
    service.call("task_next", json!({})).unwrap();

    let key = |at: usize| {
        service.engine.calls[at].1["idempotencyKey"]
            .as_str()
            .unwrap()
    };
    assert_eq!(key(0), key(1));
    assert_eq!(key(0), key(2));
    assert_eq!(
        (
            &service.engine.calls[3].1["taskId"],
            &service.engine.calls[3].1["attempt"]
        ),
        (&json!("WS-9"), &json!(2))
    );
    assert_ne!(key(5), key(0));
    assert_ne!(key(6), key(5));
}
