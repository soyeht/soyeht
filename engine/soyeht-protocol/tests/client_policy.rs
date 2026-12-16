#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use serde_json::Value;
use soyeht_protocol::{ConfigOption, PaneState, UsageProvider, client_policy::StateDot};

fn vector() -> Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../contracts/vectors/usage.json"
    );
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// The cases of `contracts/vectors/usage.json`, which the Mac client passes as well.
#[test]
fn a_selector_has_the_roles_the_vector_says() {
    for case in vector()["configRoles"].as_array().unwrap() {
        let option: ConfigOption = serde_json::from_value(case["option"].clone()).unwrap();
        let mut roles = Vec::new();
        for (role, has) in [
            ("model", option.is_model()),
            ("effort", option.is_effort()),
            ("permission", option.is_permission_mode()),
        ] {
            if has {
                roles.push(role);
            }
        }
        assert_eq!(
            Value::from(roles),
            case["roles"],
            "{}",
            case["name"].as_str().unwrap()
        );
    }
}

#[test]
fn every_provider_has_a_name() {
    let names: Vec<_> = [
        UsageProvider::Claude,
        UsageProvider::Codex,
        UsageProvider::Cursor,
    ]
    .iter()
    .map(UsageProvider::display_name)
    .collect();
    assert_eq!(names, ["Claude", "Codex", "Cursor"]);
}

fn vector_named(name: &str) -> Value {
    let path = format!(
        "{}/../../contracts/vectors/{name}.json",
        env!("CARGO_MANIFEST_DIR")
    );
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// The cases of `contracts/vectors/pane-state-presentation.json`, which the Mac client passes
/// as well.
#[test]
fn every_pane_state_is_presented_as_the_vector_says() {
    let vector = vector_named("pane-state-presentation");
    let cases = vector["states"].as_array().unwrap();
    for case in cases {
        let wire = case["state"].as_str().unwrap();
        let state: PaneState = serde_json::from_value(Value::from(wire)).unwrap();
        assert_eq!(state.as_str(), wire);
        assert_eq!(
            state.is_turn_running(),
            case["turnRunning"].as_bool().unwrap(),
            "{wire}"
        );
        let dot = match state.dot() {
            StateDot::Success => "success",
            StateDot::Accent => "accent",
            StateDot::Warning => "warning",
            StateDot::Muted => "muted",
            StateDot::Secondary => "secondary",
        };
        assert_eq!(dot, case["dot"].as_str().unwrap(), "{wire}");
    }
    let schema: Value = serde_json::from_str(soyeht_protocol::SCHEMA).unwrap();
    assert_eq!(
        cases.len(),
        schema["$defs"]["PaneState"]["enum"]
            .as_array()
            .unwrap()
            .len()
    );
}

/// The cases of `contracts/vectors/ssh-route.json`, which every client that opens the `ssh`
/// route passes (contract 22, section 4), hold the generated policy: a client that builds the
/// route from these constants gives `ssh` the arguments the cases expect.
#[test]
fn the_ssh_route_cases_hold_the_generated_policy() {
    use soyeht_protocol::client_policy as policy;
    let vector = vector_named("ssh-route");
    assert_eq!(vector["greeting"], policy::REMOTE_BRIDGE_GREETING);
    assert_eq!(vector["command"], policy::REMOTE_BRIDGE_COMMAND);
    let options = vector["options"].as_array().unwrap();
    for expected in [
        format!("ConnectTimeout={}", policy::REMOTE_SSH_CONNECT_SECONDS),
        format!("ServerAliveInterval={}", policy::REMOTE_SSH_ALIVE_SECONDS),
        format!("ServerAliveCountMax={}", policy::REMOTE_SSH_ALIVE_MISSES),
    ] {
        assert!(
            options.contains(&Value::from(expected.as_str())),
            "{expected}"
        );
    }
    let targets = vector["targets"].as_array().unwrap();
    assert!(!targets.is_empty());
    for target in targets {
        let arguments = target["arguments"].as_array().unwrap();
        let text = target["text"].as_str().unwrap();
        assert!(arguments.starts_with(options), "{text}");
        assert_eq!(arguments.last().unwrap(), policy::REMOTE_BRIDGE_COMMAND);
    }
    // The cases built by repetition stand on either side of the preamble cap.
    for case in vector["greetings"].as_array().unwrap() {
        let Some(repeated) = case["repeats"].as_str() else {
            continue;
        };
        let times = usize::try_from(case["times"].as_u64().unwrap()).unwrap();
        let ends_its_line = case["then"].as_str().unwrap().starts_with('\n');
        let preamble = repeated.len() * times + usize::from(ends_its_line);
        assert_eq!(
            case["is"] == "bridge",
            preamble <= policy::CAPS_BRIDGE_PREAMBLE_BYTES,
            "{}",
            case["why"]
        );
    }
    // The command names a user exactly when it is a user of the target grammar (contract 22,
    // section 4.2: 1 to 64 of ASCII letters, digits, ".", "_" and "-", not starting with "-").
    let in_grammar = |user: &str| {
        (1..=64).contains(&user.len())
            && !user.starts_with('-')
            && user
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
    };
    for case in vector["lingerCommands"].as_array().unwrap() {
        let command = case["command"].as_str().unwrap();
        let expected = match case["user"].as_str() {
            Some(user) if in_grammar(user) => {
                format!("{} {user}", policy::MACHINE_LINGER_COMMAND_FOR)
            }
            _ => policy::MACHINE_LINGER_COMMAND.to_owned(),
        };
        assert_eq!(command, expected, "{}", case["user"]);
    }
}
