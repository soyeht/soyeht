use super::*;

fn summary_with(large_count: u32, secret_count: u32) -> MoveSummary {
    serde_json::from_value(serde_json::json!({
        "branch": "feat/x", "head": "abc", "repoKey": "h/a/b", "origin": "https://h/a/b",
        "changedFiles": 1, "newFiles": 0, "estimatedBytes": "10", "harness": "h",
        "leftBehind": {
            "ignored": 0,
            "large": {"names": ["big.bin"], "count": large_count},
            "secret": {"names": [".env"], "count": secret_count}
        },
        "turnRunning": false, "nativeLikely": true
    }))
    .unwrap()
}

#[test]
fn stays_behind_reports_unlisted_large_and_secret_files() {
    let lines = stays_behind(&summary_with(13, 2));
    assert!(
        lines.contains(&"and 12 more large files".to_owned()),
        "{lines:?}"
    );
    assert!(
        lines.contains(&"and 1 more secret-looking file".to_owned()),
        "{lines:?}"
    );
    let exact = stays_behind(&summary_with(1, 1));
    assert!(exact.iter().all(|line| !line.contains("more")), "{exact:?}");
}
