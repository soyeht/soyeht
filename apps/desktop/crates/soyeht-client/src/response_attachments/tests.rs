use super::*;
use crate::testing::vector;
use soyeht_protocol::client_policy::{
    RESPONSE_ATTACHMENTS_AGE_MS, RESPONSE_ATTACHMENTS_BYTES, RESPONSE_ATTACHMENTS_TRANSFERS,
};

fn id(name: &str) -> [u8; 16] {
    let mut id = [0; 16];
    id[..name.len()].copy_from_slice(name.as_bytes());
    id
}

#[test]
fn the_vector_cases_are_the_rules_of_this_client() {
    let file = vector("response-attachments");
    let limits = &file["limits"];
    assert_eq!(limits["transfers"], RESPONSE_ATTACHMENTS_TRANSFERS);
    assert_eq!(limits["bytes"], RESPONSE_ATTACHMENTS_BYTES);
    assert_eq!(limits["ageMs"], RESPONSE_ATTACHMENTS_AGE_MS);
    let base = Instant::now();
    for case in file["cases"].as_array().unwrap() {
        let mut held = ResponseAttachments::default();
        for step in case["steps"].as_array().unwrap() {
            let at = base + Duration::from_millis(step["at"].as_u64().unwrap());
            let count = |key: &str| usize::try_from(step[key].as_u64().unwrap()).unwrap();
            if let Some(frame) = step["frame"].as_str() {
                held.accept(id(frame), &vec![0; count("bytes")], at);
            } else if let Some(names) = step["names"].as_str() {
                let got = held
                    .take(id(names), count("bytes"), at)
                    .map_or_else(Missing::kind, |_| "ok");
                assert_eq!(got, step["expect"], "{}", case["name"]);
            }
        }
    }
}
