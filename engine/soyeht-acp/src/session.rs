use crate::{Error, RpcError, config::Options, prompt::PromptCapabilities};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use soyeht_protocol::{AuthMethod, ProbeResult};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum AuthKind {
    Agent,
    Terminal,
    Unsupported,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NativeAuth {
    pub public: AuthMethod,
    pub kind: AuthKind,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
}

/// The notification a session reports with ([`update`]).
pub const UPDATE: &str = "session/update";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Initialization {
    /// The `agentInfo.name` of the adapter: its package name for a packaged adapter. A harness
    /// the person registered under an id of their own is still known by it.
    #[serde(default)]
    pub name: String,
    pub version: String,
    pub advertised_load: bool,
    pub auth_methods: Vec<NativeAuth>,
    /// Content beyond text and links that `session/prompt` may carry.
    #[serde(default)]
    pub prompt_capabilities: PromptCapabilities,
    /// The agent accepts ACP `additionalDirectories` on session requests.
    #[serde(default)]
    pub additional_directories: bool,
    /// The agent advertises the ACP `systemPrompt` of a session request, a field of the protocol's
    /// unstable surface. The two adapters measured that do not advertise it accept the field and
    /// ignore it, so it is sent only to an agent that does.
    #[serde(default)]
    pub system_prompt: bool,
    /// The agent accepts the ACP `logout` request and clears its credentials.
    #[serde(default)]
    pub logout: bool,
}

impl Initialization {
    pub fn parse(value: &Value) -> Result<Self, Error> {
        if value["protocolVersion"] != 1 {
            return Err(Error::UnsupportedVersion);
        }
        let mut auth_methods = Vec::new();
        if let Some(methods) = value.get("authMethods").filter(|v| !v.is_null()) {
            for method in methods
                .as_array()
                .ok_or(Error::AuthenticationMethodsNotArray)?
            {
                let id = method["id"]
                    .as_str()
                    .ok_or(Error::AuthenticationMethodMissingId)?;
                let name = method["name"]
                    .as_str()
                    .ok_or(Error::AuthenticationMethodMissingName)?;
                let kind = match method["type"].as_str() {
                    None | Some("agent") => AuthKind::Agent,
                    Some("terminal") => AuthKind::Terminal,
                    _ => AuthKind::Unsupported,
                };
                auth_methods.push(NativeAuth {
                    public: AuthMethod {
                        id: id.into(),
                        name: name.into(),
                        description: method["description"].as_str().map(str::to_owned),
                        terminal: kind == AuthKind::Terminal,
                    },
                    kind,
                    args: method
                        .get("args")
                        .filter(|v| !v.is_null())
                        .map(|v| serde_json::from_value(v.clone()))
                        .transpose()?
                        .unwrap_or_default(),
                    env: method
                        .get("env")
                        .filter(|v| !v.is_null())
                        .map(|v| serde_json::from_value(v.clone()))
                        .transpose()?
                        .unwrap_or_default(),
                });
            }
        }
        if auth_methods.len() > 32
            || serde_json::to_vec(&auth_methods)?.len() > 256 * 1024
            || auth_methods.iter().enumerate().any(|(index, method)| {
                let id = &method.public.id;
                id.is_empty()
                    || id.chars().count() > 128
                    || id.contains('\0')
                    || method.public.name.is_empty()
                    || method.public.name.chars().count() > 256
                    || method
                        .public
                        .description
                        .as_ref()
                        .is_some_and(|v| v.chars().count() > 4096)
                    || auth_methods[..index]
                        .iter()
                        .any(|prior| prior.public.id == *id)
                    || method.args.len() > 64
                    || method.env.len() > 64
                    || method
                        .args
                        .iter()
                        .any(|v| v.contains('\0') || v.len() > 16 * 1024)
                    || method.env.iter().any(|(k, v)| {
                        k.is_empty()
                            || k.contains(['=', '\0'])
                            || v.contains('\0')
                            || k.len() + v.len() > 16 * 1024
                    })
                    || method.args.iter().map(String::len).sum::<usize>()
                        + method
                            .env
                            .iter()
                            .map(|(k, v)| k.len() + v.len())
                            .sum::<usize>()
                        > 64 * 1024
            })
        {
            return Err(Error::AuthenticationMetadataTooLarge);
        }
        let version = value["agentInfo"]["version"]
            .as_str()
            .unwrap_or("unreported");
        if version.chars().count() > 256 {
            return Err(Error::AgentVersionTooLong);
        }
        let name = value["agentInfo"]["name"]
            .as_str()
            .filter(|name| name.chars().count() <= 256)
            .unwrap_or_default();
        Ok(Self {
            name: name.into(),
            version: version.into(),
            advertised_load: value["agentCapabilities"]["loadSession"]
                .as_bool()
                .unwrap_or(false),
            auth_methods,
            prompt_capabilities: PromptCapabilities::from_initialize(value),
            additional_directories:
                value["agentCapabilities"]["sessionCapabilities"]["additionalDirectories"]
                    .is_object(),
            system_prompt: value["agentCapabilities"]["sessionCapabilities"]["systemPrompt"]
                .is_object(),
            logout: value["agentCapabilities"]["auth"]["logout"].is_object(),
        })
    }
}

/// The binary digest is supplied by the launcher after hashing the executable.
/// Canonical JSON makes configuration key order irrelevant; no input is logged.
pub fn fingerprint(
    binary_digest: &str,
    reported_version: &str,
    configuration: &Value,
) -> Result<String, Error> {
    let encoded = serde_json::to_vec(&json!([binary_digest, reported_version, configuration]))
        .map_err(Error::from)?;
    Ok(format!("{:x}", Sha256::digest(encoded)))
}

pub fn probe_result(response: Result<&Value, &RpcError>) -> ProbeResult {
    match response {
        Ok(_) => ProbeResult::Worked,
        Err(error) if error.code == -32601 => ProbeResult::Unsupported,
        Err(error) if crate::rpc::is_auth_required(error) => ProbeResult::Unauthenticated,
        // ignored: any other error says nothing about whether the agent supports the method.
        Err(_) => ProbeResult::Inconclusive,
    }
}

pub fn session_id(response: &Value) -> Result<String, Error> {
    response["sessionId"]
        .as_str()
        .filter(|id| !id.is_empty() && id.chars().count() <= 128 && !id.contains('\0'))
        .map(str::to_owned)
        .ok_or(Error::MissingSessionId)
}

pub fn stop_reason(response: &Value) -> Result<&str, Error> {
    match response["stopReason"].as_str() {
        Some(
            reason @ ("end_turn" | "max_tokens" | "max_turn_requests" | "refusal" | "cancelled"),
        ) => Ok(reason),
        _ => Err(Error::MissingStopReason),
    }
}

#[derive(Debug, Clone)]
pub enum Update {
    Message {
        thought: bool,
        content: Value,
        message_id: Option<String>,
    },
    UserMessage {
        content: Value,
        message_id: Option<String>,
    },
    Tool {
        update: bool,
        fields: Value,
    },
    Plan(Value),
    Usage(Value),
    Configuration(Options),
    Mode(String),
    Commands(Vec<soyeht_protocol::AgentCommand>),
    Subagent(crate::subagents::Lifecycle),
}

impl Update {
    /// Whether the update is output of the turn that runs: what it says, thinks, plans or does.
    /// Usage, configuration, mode and the command list are not (contract 04 section 8): some
    /// adapters send them while the provider is wedged, and most send them when a session opens.
    /// An echo of the prompt says nothing either.
    pub fn is_turn_output(&self) -> bool {
        match self {
            Self::Message { .. } | Self::Tool { .. } | Self::Plan(_) | Self::Subagent(_) => true,
            Self::UserMessage { .. }
            | Self::Usage(_)
            | Self::Configuration(_)
            | Self::Mode(_)
            | Self::Commands(_) => false,
        }
    }
}

/// Session identity is checked before any update can change the owning pane.
/// `owns` accepts the pane's session and the subagent sessions it reported.
pub fn update(owns: impl Fn(&str) -> bool, params: &Value) -> Result<Option<Update>, Error> {
    if !params["sessionId"].as_str().is_some_and(owns) {
        return Err(Error::WrongSession);
    }
    let value = &params["update"];
    let kind = value["sessionUpdate"]
        .as_str()
        .ok_or(Error::MissingUpdateKind)?;
    Ok(Some(match kind {
        "user_message_chunk" => Update::UserMessage {
            content: value
                .get("content")
                .filter(|v| v.is_object())
                .ok_or(Error::MissingUserContent)?
                .clone(),
            message_id: value["messageId"].as_str().map(str::to_owned),
        },
        "agent_message_chunk" | "agent_thought_chunk" => {
            let content = value
                .get("content")
                .filter(|v| v.is_object())
                .ok_or(Error::MissingMessageContent)?;
            Update::Message {
                thought: kind == "agent_thought_chunk",
                content: content.clone(),
                message_id: value["messageId"].as_str().map(str::to_owned),
            }
        }
        "tool_call" | "tool_call_update" => {
            if !value["toolCallId"].is_string() {
                return Err(Error::MissingToolCallId);
            }
            Update::Tool {
                update: kind == "tool_call_update",
                fields: value.clone(),
            }
        }
        "plan" => Update::Plan(
            value["entries"]
                .as_array()
                .map(|v| json!(v))
                .ok_or(Error::MissingPlanEntries)?,
        ),
        "usage_update" => Update::Usage(value.clone()),
        "config_option_update" => {
            // One that names no options says nothing of them.
            if value["configOptions"].is_null() {
                return Ok(None);
            }
            Update::Configuration(Options::from_response(value)?)
        }
        "current_mode_update" => Update::Mode(
            value["currentModeId"]
                .as_str()
                .ok_or(Error::MissingModeId)?
                .into(),
        ),
        "available_commands_update" => Update::Commands(crate::commands::parse(value)?),
        "subagent_spawned" => Update::Subagent(crate::subagents::spawned(value)?),
        "subagent_state_update" => Update::Subagent(crate::subagents::finished(value)?),
        _ => return Ok(None),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_adapter_is_known_by_the_name_it_reports() {
        let named = |name: Value| {
            Initialization::parse(&json!({"protocolVersion":1,"agentInfo":{"name":name}})).unwrap()
        };
        assert_eq!(named(json!("@scope/adapter")).name, "@scope/adapter");
        assert_eq!(named(json!(7)).name, "");
        assert_eq!(named(json!("a".repeat(257))).name, "");
        let anonymous = Initialization::parse(&json!({"protocolVersion":1})).unwrap();
        assert_eq!(anonymous.name, "");
    }

    #[test]
    fn only_what_an_agent_at_work_sends_is_turn_output() {
        let is_output = |fields: Value| {
            update(|_| true, &json!({"sessionId":"s","update":fields}))
                .unwrap()
                .unwrap()
                .is_turn_output()
        };
        let text = json!({"type":"text","text":"x"});
        for fields in [
            json!({"sessionUpdate":"agent_message_chunk","content":text}),
            json!({"sessionUpdate":"agent_thought_chunk","content":text}),
            json!({"sessionUpdate":"tool_call","toolCallId":"1","title":"Read"}),
            json!({"sessionUpdate":"plan","entries":[]}),
        ] {
            assert!(is_output(fields.clone()), "{fields}");
        }
        for fields in [
            json!({"sessionUpdate":"user_message_chunk","content":text}),
            json!({"sessionUpdate":"usage_update","used":1,"size":10}),
            json!({"sessionUpdate":"current_mode_update","currentModeId":"plan"}),
            json!({"sessionUpdate":"available_commands_update","availableCommands":[]}),
        ] {
            assert!(!is_output(fields.clone()), "{fields}");
        }
    }

    #[test]
    fn capability_claims_do_not_turn_parameter_errors_into_proof() {
        let initialization = Initialization::parse(
            &json!({"protocolVersion":1,"agentCapabilities":{"loadSession":true}}),
        )
        .unwrap();
        assert!(initialization.advertised_load);
        assert!(!initialization.additional_directories);
        let directories = Initialization::parse(&json!({"protocolVersion":1,
            "agentCapabilities":{"sessionCapabilities":{"additionalDirectories":{}}}}))
        .unwrap();
        assert!(directories.additional_directories);
        assert!(!directories.system_prompt);
        let prompt = Initialization::parse(&json!({"protocolVersion":1,
            "agentCapabilities":{"sessionCapabilities":{"systemPrompt":{"mode":{"override":{}}}}}}))
        .unwrap();
        assert!(prompt.system_prompt);
        for (code, expected) in [
            (-32601, ProbeResult::Unsupported),
            (-32000, ProbeResult::Unauthenticated),
            (-32602, ProbeResult::Inconclusive),
            (-32002, ProbeResult::Inconclusive),
        ] {
            assert_eq!(
                probe_result(Err(&RpcError {
                    code,
                    message: "test".into(),
                    data: None
                })),
                expected
            );
        }
        assert!(Initialization::parse(&json!({"protocolVersion":2})).is_err());
        assert!(stop_reason(&json!({"_meta":{}})).is_err());
        assert_eq!(
            stop_reason(&json!({"stopReason":"cancelled"})).unwrap(),
            "cancelled"
        );
    }

    #[test]
    fn terminal_auth_is_a_separate_invocation_and_fingerprint_tracks_inputs() {
        let value = json!({"protocolVersion":1,"agentInfo":{"version":"7"},"authMethods":[{"id":"login","name":"Sign in","type":"terminal","args":["login"],"env":{"MODE":"login"}},{"id":"browser","name":"Browser"}]});
        let info = Initialization::parse(&value).unwrap();
        assert_eq!(info.auth_methods[0].kind, AuthKind::Terminal);
        assert_eq!(info.auth_methods[0].args, ["login"]);
        assert_eq!(info.auth_methods[1].kind, AuthKind::Agent);
        let a = fingerprint("digest", "7", &json!({"b":2,"a":1})).unwrap();
        assert_eq!(
            a,
            fingerprint("digest", "7", &json!({"a":1,"b":2})).unwrap()
        );
        assert_ne!(
            a,
            fingerprint("different", "7", &json!({"a":1,"b":2})).unwrap()
        );
        assert_ne!(
            a,
            fingerprint("digest", "8", &json!({"a":1,"b":2})).unwrap()
        );
        assert_ne!(
            a,
            fingerprint("digest", "7", &json!({"a":2,"b":2})).unwrap()
        );
    }

    #[test]
    fn sign_out_is_offered_only_when_the_agent_advertises_logout() {
        let plain = json!({"protocolVersion":1,"agentCapabilities":{"auth":{}}});
        assert!(!Initialization::parse(&plain).unwrap().logout);
        assert!(
            !Initialization::parse(&json!({"protocolVersion":1}))
                .unwrap()
                .logout
        );
        let advertised = json!({"protocolVersion":1,"agentCapabilities":{"auth":{"logout":{}}}});
        assert!(Initialization::parse(&advertised).unwrap().logout);
    }

    #[test]
    fn native_metadata_cannot_break_public_ids_or_launch_limits() {
        let valid = json!({"protocolVersion":1,"agentInfo":{"version":"1"},
            "authMethods":[{"id":"login","name":"Sign in","type":"terminal","args":["login"],"env":{"MODE":"login"}}]});
        assert!(Initialization::parse(&valid).is_ok());
        for (field, value) in [
            ("id", json!("")),
            ("id", json!("x".repeat(129))),
            ("name", json!("x".repeat(257))),
            ("description", json!("x".repeat(4097))),
            ("args", json!(["x".repeat(16 * 1024 + 1)])),
            ("env", json!({"BAD=KEY":"x"})),
        ] {
            let mut rejected = valid.clone();
            rejected["authMethods"][0][field] = value;
            assert!(
                Initialization::parse(&rejected).is_err(),
                "accepted invalid {field}"
            );
        }
        let mut duplicate = valid.clone();
        duplicate["authMethods"]
            .as_array_mut()
            .unwrap()
            .push(valid["authMethods"][0].clone());
        assert!(Initialization::parse(&duplicate).is_err());
        let mut version = valid;
        version["agentInfo"]["version"] = json!("x".repeat(257));
        assert!(Initialization::parse(&version).is_err());
        assert!(session_id(&json!({"sessionId":"x".repeat(129)})).is_err());
        assert!(session_id(&json!({"sessionId":"x".repeat(128)})).is_ok());
    }

    #[test]
    fn updates_cannot_cross_session_boundaries() {
        let params = json!({"sessionId":"one","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"hello"}}});
        assert!(update(|id| id == "two", &params).is_err());
        assert!(matches!(
            update(|id| id == "one", &params).unwrap(),
            Some(Update::Message { thought: false, .. })
        ));
        assert!(
            update(
                |id| id == "one",
                &json!({"sessionId":"one","update":{"sessionUpdate":"_future"}})
            )
            .unwrap()
            .is_none()
        );
    }

    #[test]
    fn message_identity_survives_acp_update_parsing() {
        let params = json!({"sessionId":"one","update":{"sessionUpdate":"agent_message_chunk","messageId":"first","content":{"type":"text","text":"One"}}});
        assert!(matches!(
            update(|id| id == "one", &params).unwrap(),
            Some(Update::Message { message_id: Some(id), .. }) if id == "first"
        ));
    }

    #[test]
    fn a_configuration_update_that_names_no_options_changes_none() {
        let silent = json!({"sessionId":"one","update":{"sessionUpdate":"config_option_update"}});
        assert!(update(|id| id == "one", &silent).unwrap().is_none());
        let empty = json!({"sessionId":"one","update":{
            "sessionUpdate":"config_option_update","configOptions":[]}});
        assert!(matches!(
            update(|id| id == "one", &empty).unwrap(),
            Some(Update::Configuration(options)) if options.values.is_empty()
        ));
    }
}
