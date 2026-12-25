//! What the log says about a handshake the engine refuses.

use crate::errors;
use serde_json::Value;
use soyeht_platform::log::{Failure as _, Line};

/// A client that reconnects with stale credentials leaves no other trace than
/// its refused handshakes. The record names the client it declared (only when
/// that is a plain label) and the engine's own fixed reason, never a credential.
fn refused_handshake_record(connection: &str, params: &Value, error: &errors::Error) -> Line {
    let client = params["client"].as_str().filter(|name| {
        (1..=32).contains(&name.len())
            && name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
    });
    Line::new("engine.handshake_refused")
        .field("connectionId", connection)
        .field_opt("client", client)
        .field("kind", error.failure_kind())
        .field("reason", error)
}

pub(crate) fn log_refused_handshake(connection: &str, params: &Value, error: &errors::Error) {
    refused_handshake_record(connection, params, error).emit();
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn object(line: &Line) -> Value {
        serde_json::from_str(&line.json()).unwrap()
    }

    #[test]
    fn a_refused_handshake_names_a_plain_client_and_never_a_credential() {
        let params = json!({
            "client": "soyeht-mcp",
            "binding": "secret-binding",
            "deviceToken": "secret-token",
            "proof": "secret-proof",
        });
        let record = object(&refused_handshake_record(
            "connection",
            &params,
            &errors::unauthorized("Unknown agent binding"),
        ));
        assert_eq!(record["client"], "soyeht-mcp");
        assert_eq!(record["kind"], "unauthorized");
        assert_eq!(record["reason"], "Unknown agent binding");
        assert!(!record.to_string().contains("secret"));
    }

    #[test]
    fn a_client_label_that_is_not_plain_is_not_logged() {
        for label in ["", "has space", "path/like", "x".repeat(33).as_str()] {
            let record = object(&refused_handshake_record(
                "connection",
                &json!({"client": label}),
                &errors::unauthorized("Unknown or revoked device"),
            ));
            assert!(record["client"].is_null(), "{label}");
        }
    }
}
