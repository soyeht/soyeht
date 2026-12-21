//! The plain line of an agent's Markdown (`contracts/vectors/plain-line.json`); the Swift client
//! passes the same file.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use serde_json::Value;
use soyeht_client::markdown::plain_line;

const VECTORS: &str = include_str!("../../../../../contracts/vectors/plain-line.json");

#[test]
fn every_vector_gives_its_line() {
    let file: Value = serde_json::from_str(VECTORS).unwrap();
    let cases = file["cases"].as_array().unwrap();
    assert!(!cases.is_empty());
    for case in cases {
        let (name, markdown, line) = (
            case["name"].as_str().unwrap(),
            case["markdown"].as_str().unwrap(),
            case["line"].as_str().unwrap(),
        );
        assert_eq!(plain_line(markdown), line, "{name}");
    }
}
