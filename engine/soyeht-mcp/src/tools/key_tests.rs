use super::{TOOLS, mutating};
use serde_json::Value;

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
