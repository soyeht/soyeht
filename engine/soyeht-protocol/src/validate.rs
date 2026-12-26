use crate::{Error, Request, Result, SCHEMA};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::Value;
use std::sync::OnceLock;

fn schema() -> Result<&'static Value> {
    static PARSED: OnceLock<Option<Value>> = OnceLock::new();
    PARSED
        .get_or_init(|| serde_json::from_str(SCHEMA).ok())
        .as_ref()
        .ok_or(Error::InvalidEmbeddedSchema)
}

pub fn parameters(method: &str, value: &Value) -> Result<Request> {
    let schema = schema()?;
    let registry = &schema["x-methods"];
    let definition = registry.get(method).ok_or(Error::UnknownMethod)?;
    if !valid(schema, &definition["params"], value) {
        return Err(Error::InvalidParameters);
    }
    serde_json::from_value(serde_json::json!({"method":method,"params":value}))
        .map_err(|_| Error::InvalidParameters)
}

pub fn result(method: &str, value: &Value) -> Result<()> {
    let schema = schema()?;
    let registry = &schema["x-methods"];
    let definition = registry.get(method).ok_or(Error::UnknownMethod)?;
    if valid(schema, &definition["result"], value) {
        Ok(())
    } else {
        Err(Error::InvalidParameters)
    }
}

/// Returns the first parameter name (or dotted path) that fails validation for `method`, if known.
pub fn invalid_parameter(method: &str, value: &Value) -> Option<String> {
    let Ok(schema) = schema() else {
        return None;
    };
    let definition = schema["x-methods"].get(method)?;
    first_invalid(schema, &definition["params"], value).filter(|field| !field.is_empty())
}

fn valid(schema: &Value, rule: &Value, value: &Value) -> bool {
    first_invalid(schema, rule, value).is_none()
}

fn first_invalid(schema: &Value, rule: &Value, value: &Value) -> Option<String> {
    if let Some(reference) = rule.get("$ref").and_then(Value::as_str) {
        let Some(target) = reference
            .strip_prefix("#/$defs/")
            .and_then(|name| schema["$defs"].get(name))
        else {
            return Some(String::new());
        };
        return first_invalid(schema, target, value);
    }
    if let Some(branches) = rule.get("oneOf").and_then(Value::as_array) {
        return (branches
            .iter()
            .filter(|branch| valid(schema, branch, value))
            .count()
            != 1)
            .then(String::new);
    }
    if rule
        .get("enum")
        .and_then(Value::as_array)
        .is_some_and(|options| !options.contains(value))
    {
        return Some(String::new());
    }
    match rule.get("type").and_then(Value::as_str) {
        None => None,
        Some("null") => (!value.is_null()).then(String::new),
        Some("boolean") => (!value.is_boolean()).then(String::new),
        Some("string") => (!valid_string(rule, value)).then(String::new),
        Some(kind @ ("integer" | "number")) => (!valid_number(kind, rule, value)).then(String::new),
        Some("array") => match value.as_array() {
            Some(items) => items
                .iter()
                .find_map(|item| first_invalid(schema, &rule["items"], item)),
            None => Some(String::new()),
        },
        Some("object") => first_invalid_object(schema, rule, value),
        _ => Some(String::new()),
    }
}

fn valid_string(rule: &Value, value: &Value) -> bool {
    let Some(text) = value.as_str() else {
        return false;
    };
    let length = text.chars().count() as u64;
    if rule
        .get("minLength")
        .and_then(Value::as_u64)
        .is_some_and(|minimum| length < minimum)
        || rule
            .get("maxLength")
            .and_then(Value::as_u64)
            .is_some_and(|maximum| length > maximum)
    {
        return false;
    }
    if let Some(pattern) = rule.get("pattern").and_then(Value::as_str)
        && !matches_pattern(pattern, text)
    {
        return false;
    }
    rule.get("contentEncoding").and_then(Value::as_str) != Some("base64")
        || STANDARD.decode(text).is_ok()
}

fn valid_number(kind: &str, rule: &Value, value: &Value) -> bool {
    if kind == "integer" && !value.is_i64() && !value.is_u64() {
        return false;
    }
    let Some(number) = value.as_f64() else {
        return false;
    };
    !rule
        .get("minimum")
        .and_then(Value::as_f64)
        .is_some_and(|minimum| number < minimum)
        && !rule
            .get("maximum")
            .and_then(Value::as_f64)
            .is_some_and(|maximum| number > maximum)
}

fn first_invalid_object(schema: &Value, rule: &Value, value: &Value) -> Option<String> {
    let Some(object) = value.as_object() else {
        return Some(String::new());
    };
    if let Some(keys) = rule["required"].as_array() {
        for key in keys {
            let Some(name) = key.as_str() else {
                return Some(String::new());
            };
            if !object.contains_key(name) {
                return Some(name.to_owned());
            }
        }
    }
    let Some(properties) = rule["properties"].as_object() else {
        return Some(String::new());
    };
    for (key, child) in properties {
        if let Some(child_value) = object.get(key)
            && let Some(sub) = first_invalid(schema, child, child_value)
        {
            return Some(if sub.is_empty() {
                key.clone()
            } else {
                format!("{key}.{sub}")
            });
        }
    }
    None
}

/// The patterns the schema uses: a `Decimal` (an unsigned 64-bit number without a leading zero) and a
/// lower-case SHA-256. A pattern this does not know matches nothing, so a schema that adds one fails
/// here and not silently.
fn matches_pattern(pattern: &str, text: &str) -> bool {
    match pattern {
        "^(0|[1-9][0-9]*)$" => {
            text.bytes().all(|byte| byte.is_ascii_digit())
                && text.parse::<u64>().is_ok()
                && !(text.len() > 1 && text.starts_with('0'))
        }
        "^[0-9a-f]{64}$" => {
            text.len() == 64
                && text
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn validates_bounds_and_types_before_dispatch() {
        let mut params = json!({"paneId":"pane-1","cols":80,"rows":24,"idempotencyKey":"key-1"});
        assert!(parameters("pane.resize", &params).is_ok());
        for cols in [json!(0), json!(1001), json!("80"), json!(-1)] {
            params["cols"] = cols;
            assert!(parameters("pane.resize", &params).is_err());
        }
        assert!(parameters("pane.close", &json!({"paneId":"pane-1"})).is_err());
        assert!(parameters("events.subscribe", &json!({"since":"18446744073709551616"})).is_err());
        assert!(parameters("events.subscribe", &json!({"since":"+1"})).is_err());
        assert!(parameters("events.subscribe", &json!({"since":"01"})).is_err());
    }

    #[test]
    fn a_hash_is_64_lower_case_hexadecimal_characters() {
        let hash = "0123456789abcdef".repeat(4);
        assert!(matches_pattern("^[0-9a-f]{64}$", &hash));
        assert!(!matches_pattern("^[0-9a-f]{64}$", &hash.to_uppercase()));
        assert!(!matches_pattern("^[0-9a-f]{64}$", &hash[1..]));
        assert!(!matches_pattern(
            "^[0-9a-f]{64}$",
            &format!("{}g", &hash[1..])
        ));
        assert!(!matches_pattern("^unknown$", "unknown"));
    }

    #[test]
    fn task_entry_points_enforce_preservation_and_review_fields() {
        let create = json!({
            "workspaceId": "workspace-1",
            "title": "Keep the contract",
            "mustNotChange": "Existing sessions keep working",
            "idempotencyKey": "create-1"
        });
        assert!(parameters("task.create", &create).is_ok());
        let mut empty_preservation = create;
        empty_preservation["mustNotChange"] = json!("");
        assert!(parameters("task.create", &empty_preservation).is_err());

        let complete = json!({
            "workspaceId": "workspace-1",
            "taskId": "WS-1",
            "summary": "Done",
            "contractChanges": [],
            "outOfScopeEdits": [],
            "idempotencyKey": "complete-1"
        });
        assert!(parameters("task.complete", &complete).is_ok());
        for field in ["contractChanges", "outOfScopeEdits"] {
            let mut missing = complete.clone();
            missing.as_object_mut().map(|value| value.remove(field));
            assert!(parameters("task.complete", &missing).is_err());
        }
    }

    #[test]
    fn usage_refresh_requires_a_known_provider_and_idempotency_key() {
        let refresh = json!({"provider":"claude","idempotencyKey":"usage-1"});
        assert!(parameters("usage.refresh", &refresh).is_ok());
        assert!(parameters("usage.refresh", &json!({"idempotencyKey":"usage-all"})).is_ok());
        assert!(
            parameters(
                "usage.refresh",
                &json!({"provider":"future","idempotencyKey":"usage-2"})
            )
            .is_err()
        );
        assert!(parameters("usage.refresh", &json!({"provider":"claude"})).is_err());
    }

    #[test]
    fn validates_public_method_results_against_the_same_registry() {
        let value = serde_json::json!({"paneId":"pane-1","completed":true});
        assert!(result("web.click", &value).is_ok());
        assert!(result("web.click", &serde_json::json!({"paneId":"pane-1"})).is_err());
        assert!(result("missing.method", &value).is_err());
    }
}
