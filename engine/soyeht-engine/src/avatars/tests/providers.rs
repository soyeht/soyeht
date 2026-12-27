//! The image providers and their keys through the engine's own dispatch (ADR 0181, contract 19
//! section 11).

use super::*;
use soyeht_image::Vault;
use std::path::Path;

const CLOUD: &str = "openai-compatible-image-edit";
const LOCAL: &str = "qwen-image-2.1-comfyui";
const KEY: &str = "sk-test-0123456789abcdef";
const ADDRESS: &str = "https://images.example.com/v1";

fn provider_of(rig: &mut Rig, id: &str) -> Value {
    let listed = rig.call("avatar.providers", json!({})).unwrap();
    listed["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|provider| provider["id"] == id)
        .unwrap()
        .clone()
}

/// Every file under `folder` that holds `needle`.
fn files_holding(folder: &Path, needle: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut pending = vec![folder.to_owned()];
    while let Some(folder) = pending.pop() {
        for entry in std::fs::read_dir(folder).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else if std::fs::read(&path).is_ok_and(|bytes| {
                bytes
                    .windows(needle.len())
                    .any(|part| part == needle.as_bytes())
            }) {
                found.push(path.to_string_lossy().into_owned());
            }
        }
    }
    found
}

#[test]
fn the_catalogue_is_listed_with_what_a_screen_says_before_the_first_use() {
    let mut rig = Rig::new();
    let local = provider_of(&mut rig, LOCAL);
    assert_eq!(local["locality"], "local");
    assert_eq!(local["sends"], json!([]));
    assert_eq!(local["needsKey"], false);
    assert_eq!(local["keySet"], false);
    assert_eq!(local["endpoint"], "http://127.0.0.1:8188");
    assert_eq!(local["model"], "qwen-image-2.1");
    assert_eq!(local["takesModel"], false);
    assert_eq!(local["license"]["commercialUse"], false);
    let cloud = provider_of(&mut rig, CLOUD);
    assert_eq!(cloud["locality"], "cloud");
    assert_eq!(cloud["sends"], json!(["picture", "text"]));
    assert_eq!(cloud["needsKey"], true);
    assert_eq!(cloud["keyHosts"], json!([]));
    assert!(cloud.get("endpoint").is_none() && cloud["takesModel"] == true);
    assert!(cloud["license"].get("commercialUse").is_none());
}

#[test]
fn a_key_is_stored_for_its_provider_and_address_and_is_never_echoed() {
    let mut rig = Rig::new();
    let stored = rig
        .call(
            "avatar.provider.key.set",
            json!({"providerId": CLOUD, "endpoint": ADDRESS, "key": KEY}),
        )
        .unwrap();
    assert_eq!(stored["provider"]["keySet"], true);
    assert_eq!(
        stored["provider"]["keyHosts"],
        json!(["images.example.com:443"])
    );
    assert!(!stored.to_string().contains(KEY));
    // It is the vault `soyeht avatar key set` writes: a call to this address finds it, another does not.
    let vault = Vault::new(&rig.directory);
    let found = vault.key_for(CLOUD, "images.example.com:443").unwrap();
    assert_eq!(found.expose(), KEY);
    assert!(vault.key_for(CLOUD, "other.example.com:443").is_err());
    let listed = provider_of(&mut rig, CLOUD);
    assert_eq!(listed["keySet"], true);
    assert!(!listed.to_string().contains(KEY));
    // Another address is another key; setting one again replaces it.
    rig.call(
        "avatar.provider.key.set",
        json!({"providerId": CLOUD, "endpoint": "https://other.example.com/v1", "key": "sk-other-0000"}),
    )
    .unwrap();
    rig.call(
        "avatar.provider.key.set",
        json!({"providerId": CLOUD, "endpoint": ADDRESS, "key": "sk-replaced-1111"}),
    )
    .unwrap();
    let found = vault.key_for(CLOUD, "images.example.com:443").unwrap();
    assert_eq!(found.expose(), "sk-replaced-1111");
    assert_eq!(
        provider_of(&mut rig, CLOUD)["keyHosts"],
        json!(["images.example.com:443", "other.example.com:443"])
    );
}

#[test]
fn a_key_goes_for_one_address_or_for_every_address_and_forgetting_what_is_not_there_is_not_an_error()
 {
    let mut rig = Rig::new();
    for address in [ADDRESS, "https://other.example.com/v1"] {
        rig.call(
            "avatar.provider.key.set",
            json!({"providerId": CLOUD, "endpoint": address, "key": KEY}),
        )
        .unwrap();
    }
    let cleared = rig
        .call(
            "avatar.provider.key.clear",
            json!({"providerId": CLOUD, "endpoint": "images.example.com:443"}),
        )
        .unwrap();
    assert_eq!(
        cleared["provider"]["keyHosts"],
        json!(["other.example.com:443"])
    );
    let bad = rig.call(
        "avatar.provider.key.clear",
        json!({"providerId": CLOUD, "endpoint": "mailto:user@example.com"}),
    );
    assert_eq!(kind(&bad), ErrorKind::InvalidParams);
    let cleared = rig
        .call("avatar.provider.key.clear", json!({"providerId": CLOUD}))
        .unwrap();
    assert_eq!(cleared["provider"]["keySet"], false);
    let again = rig
        .call("avatar.provider.key.clear", json!({"providerId": CLOUD}))
        .unwrap();
    assert_eq!(again["provider"]["keyHosts"], json!([]));
    assert!(files_holding(&rig.directory, KEY).is_empty());
}

#[test]
fn a_key_that_cannot_be_used_is_refused_and_no_message_repeats_it() {
    let mut rig = Rig::new();
    let longest = "k".repeat(limits::AVATAR_IMAGE_KEY_CHARS);
    rig.call(
        "avatar.provider.key.set",
        json!({"providerId": CLOUD, "endpoint": ADDRESS, "key": longest}),
    )
    .unwrap();
    let too_long = "k".repeat(limits::AVATAR_IMAGE_KEY_CHARS + 1);
    let spaced = "sk with a space";
    let quoted = "sk-with\"a-quote";
    for key in [too_long.as_str(), spaced, quoted, "sk-ünicode-key"] {
        let refused = rig.call(
            "avatar.provider.key.set",
            json!({"providerId": CLOUD, "endpoint": ADDRESS, "key": key}),
        );
        assert_eq!(kind(&refused), ErrorKind::InvalidParams, "{key:?}");
        assert!(!format!("{:?}", refused.unwrap_err()).contains(key));
    }
    // What is wrong with the rest of the request is said without the key.
    let cases = [
        json!({"providerId": "no-such-provider", "key": KEY}),
        json!({"providerId": LOCAL, "key": KEY}),
        json!({"providerId": CLOUD, "endpoint": "http://images.example.com/v1", "key": KEY}),
        json!({"providerId": CLOUD, "endpoint": "https://user:pass@images.example.com/v1", "key": KEY}),
        json!({"providerId": CLOUD, "endpoint": ADDRESS}),
        json!({"providerId": CLOUD, "endpoint": ADDRESS, "key": 12}),
        json!({"endpoint": ADDRESS, "key": KEY}),
    ];
    for (case, params) in cases.into_iter().enumerate() {
        let refused = rig.call("avatar.provider.key.set", params);
        let expected = if case == 0 {
            ErrorKind::NotFound
        } else {
            ErrorKind::InvalidParams
        };
        assert_eq!(kind(&refused), expected, "case {case}");
        assert!(
            !format!("{:?}", refused.unwrap_err()).contains(KEY),
            "case {case}"
        );
    }
    let cloud = provider_of(&mut rig, CLOUD);
    assert_eq!(cloud["keyHosts"], json!(["images.example.com:443"]));
}

#[test]
fn the_key_is_in_the_vault_and_nowhere_else_and_the_call_leaves_no_event() {
    let mut rig = Rig::new();
    let events = rig.core.store.replay(0).unwrap().1.len();
    rig.call(
        "avatar.provider.key.set",
        json!({"providerId": CLOUD, "endpoint": ADDRESS, "key": KEY}),
    )
    .unwrap();
    rig.call("avatar.providers", json!({})).unwrap();
    assert_eq!(rig.core.store.replay(0).unwrap().1.len(), events);
    let holders = files_holding(&rig.directory, KEY);
    assert_eq!(holders.len(), 1, "{holders:?}");
    assert!(holders[0].contains("image-keys"));
}

#[test]
fn an_agent_and_a_chief_have_none_of_the_provider_calls_and_a_device_has_all() {
    let mut rig = Rig::new();
    let calls = [
        ("avatar.providers", json!({})),
        (
            "avatar.provider.key.set",
            json!({"providerId": CLOUD, "endpoint": ADDRESS, "key": KEY}),
        ),
        ("avatar.provider.key.clear", json!({"providerId": CLOUD})),
    ];
    rig.refuses_agent_and_chief(&calls);
    assert!(files_holding(&rig.directory, KEY).is_empty());
    let device = rig.connect(Role::HumanDevice, Some("phone"));
    for (method, params) in &calls {
        rig.call_as(&device, method, params.clone()).unwrap();
    }
}

#[test]
fn an_address_too_long_for_the_list_of_hosts_stores_no_key_and_the_list_still_answers() {
    let mut rig = Rig::new();
    let long = format!(
        "https://{}.example.com/v1",
        "a".repeat(limits::AVATAR_IMAGE_TEXT_CHARS)
    );
    let refused = rig.call(
        "avatar.provider.key.set",
        json!({"providerId": CLOUD, "endpoint": long, "key": KEY}),
    );
    assert_eq!(kind(&refused), ErrorKind::InvalidParams);
    assert!(files_holding(&rig.directory, KEY).is_empty());
    // The one at the limit is stored and listed, and a list that fits the contract is answered.
    let fits = format!(
        "https://{}.example.com/v1",
        "a".repeat(limits::AVATAR_IMAGE_TEXT_CHARS - ".example.com:443".len())
    );
    rig.call(
        "avatar.provider.key.set",
        json!({"providerId": CLOUD, "endpoint": fits, "key": KEY}),
    )
    .unwrap();
    assert_eq!(
        provider_of(&mut rig, CLOUD)["keyHosts"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}
