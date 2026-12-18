//! The names a move never carries (contract 26, section 5.4): the generated list is the contract's
//! list, and the cases of `contracts/vectors/move.json` come out the same way.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use serde_json::Value;
use soyeht_protocol::move_rules::SECRET_NAMES;

/// The rule of the section: `*` is any run of characters, and case does not matter.
fn matches(pattern: &str, name: &str) -> bool {
    let (pattern, name) = (pattern.to_lowercase(), name.to_lowercase());
    let parts: Vec<&str> = pattern.split('*').collect();
    let (first, rest) = parts.split_first().unwrap();
    let Some(mut tail) = name.strip_prefix(first) else {
        return false;
    };
    let Some((last, middle)) = rest.split_last() else {
        return tail.is_empty();
    };
    for part in middle {
        let Some(at) = tail.find(part) else {
            return false;
        };
        tail = &tail[at + part.len()..];
    }
    tail.ends_with(last)
}

fn vector() -> Value {
    serde_json::from_str(include_str!("../../../contracts/vectors/move.json")).unwrap()
}

#[test]
fn the_generated_list_is_the_contracts_list() {
    let schema: Value = serde_json::from_str(soyeht_protocol::SCHEMA).unwrap();
    let written: Vec<&str> = schema["x-moveSecretNames"]
        .as_array()
        .unwrap()
        .iter()
        .map(|name| name.as_str().unwrap())
        .collect();
    assert_eq!(SECRET_NAMES.to_vec(), written);
}

#[test]
fn the_names_of_the_vector_come_out_the_same() {
    for case in vector()["secretNames"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let found = SECRET_NAMES.iter().any(|pattern| matches(pattern, name));
        assert_eq!(found, case["secret"].as_bool().unwrap(), "{name}");
    }
}

#[test]
fn the_matcher_reads_a_star_as_any_run() {
    assert!(matches(".env.*", ".env.local"));
    assert!(!matches(".env.*", ".env"));
    assert!(matches("*.pem", "A.PEM"));
    assert!(!matches("*.pem", "a.pem.bak"));
    assert!(matches("credentials*", "credentials"));
    assert!(matches("a*b*c", "axxbyyc"));
    assert!(!matches("a*b*c", "axxcyyb"));
}
