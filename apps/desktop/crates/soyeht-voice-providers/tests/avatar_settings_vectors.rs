//! What a cloud provider and a restricted licence show before the provider is chosen, against
//! `contracts/vectors/avatar-settings.json`, which the Apple clients pass too.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use serde_json::Value;
use soyeht_voice_providers::{CloudPayload, CloudProviderInfo, ProviderLicense, research_label};

const VECTORS: &str = include_str!("../../../../../contracts/vectors/avatar-settings.json");

fn payload(word: &str) -> CloudPayload {
    match word {
        "audio" => CloudPayload::Audio,
        "vocabulary" => CloudPayload::Vocabulary,
        "text" => CloudPayload::Text,
        other => panic!("a payload the contract does not have: {other}"),
    }
}

#[test]
fn what_a_cloud_provider_receives_is_said_as_the_vector_says() {
    let vector: Value = serde_json::from_str(VECTORS).unwrap();
    for case in vector["disclosures"].as_array().unwrap() {
        let cloud = CloudProviderInfo {
            host: case["host"].as_str().unwrap().to_owned(),
            sends: case["sends"]
                .as_array()
                .unwrap()
                .iter()
                .map(|word| payload(word.as_str().unwrap()))
                .collect(),
            terms_url: None,
            requires_key: true,
            sent_unencrypted: case["sentUnencrypted"].as_bool().unwrap(),
        };
        assert_eq!(
            cloud.disclosure(),
            case["text"].as_str().unwrap(),
            "{}",
            case["name"]
        );
    }
}

#[test]
fn a_restricted_license_is_labeled_as_the_vector_says() {
    let vector: Value = serde_json::from_str(VECTORS).unwrap();
    for case in vector["licenseLabels"].as_array().unwrap() {
        let licenses: Vec<ProviderLicense> = case["licenses"]
            .as_array()
            .unwrap()
            .iter()
            .map(|license| ProviderLicense {
                name: license["name"].as_str().unwrap().to_owned(),
                url: None,
                commercial_use: license["commercialUse"].as_bool(),
            })
            .collect();
        let refs: Vec<&ProviderLicense> = licenses.iter().collect();
        assert_eq!(
            research_label(&refs).as_deref(),
            case["label"].as_str(),
            "{}",
            case["name"]
        );
    }
}
