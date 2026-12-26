use super::*;
use crate::testing::vector;
use soyeht_protocol::client_policy::MOVE_REFUSAL_TOO_LARGE;

fn finding(reason: &str, fills: &serde_json::Value) -> MoveFinding {
    let text = |key: &str| fills.get(key).and_then(|value| value.as_str());
    let subject = ["name", "folder", "operation"]
        .iter()
        .find_map(|key| text(key))
        .map(str::to_owned);
    serde_json::from_value(serde_json::json!({
        "reason": reason,
        "subject": subject,
    }))
    .expect("a finding")
}

#[test]
fn every_refusal_of_the_vector_reads_as_its_sentence() {
    let vector = vector("move");
    let cases = vector["refusals"].as_array().expect("refusals");
    assert!(cases.len() >= 25);
    for case in cases {
        let fills = &case["fills"];
        let named = |key: &str| fills[key].as_str().unwrap_or_default();
        let text = if case["reason"] == "too_large" {
            // The vector writes the sizes as the person reads them; the engine sends bytes, so the
            // sentence is filled from those words.
            fill(
                MOVE_REFUSAL_TOO_LARGE,
                &[("size", named("size")), ("limit", named("limit"))],
            )
        } else {
            refusal(
                &finding(case["reason"].as_str().unwrap(), fills),
                Names {
                    machine: named("machine"),
                    source: named("source"),
                    harness: named("harness"),
                },
            )
        };
        assert_eq!(text, case["text"].as_str().unwrap(), "{}", case["key"]);
    }
}

#[test]
fn every_warning_of_the_vector_reads_as_its_sentence() {
    let vector = vector("move");
    let cases = vector["warnings"].as_array().expect("warnings");
    assert!(cases.len() >= 5);
    for case in cases {
        let warned = serde_json::from_value(serde_json::json!({
            "kind": case["kind"], "subject": case["subject"],
        }))
        .unwrap();
        let names = Names {
            machine: case["here"].as_str().unwrap_or(MOVE_THIS_COMPUTER),
            ..Names::default()
        };
        assert_eq!(warning(&warned, names), case["text"], "{case}");
    }
}

#[test]
fn a_reason_this_build_does_not_know_says_the_general_sentence() {
    let finding: MoveFinding =
        serde_json::from_value(serde_json::json!({"reason": "from_the_future"})).unwrap();
    assert_eq!(refusal(&finding, Names::default()), MOVE_REFUSAL_OTHER);
}

#[test]
fn a_source_with_no_name_is_this_computer() {
    let finding: MoveFinding =
        serde_json::from_value(serde_json::json!({"reason": "push_failed"})).unwrap();
    let text = refusal(&finding, Names::default());
    assert!(
        text.contains("Check that this computer can reach the origin"),
        "{text}"
    );
}

#[test]
fn a_size_and_a_limit_are_written_as_the_person_reads_them() {
    let finding: MoveFinding = serde_json::from_value(serde_json::json!({
        "reason": "too_large", "size": "109051904", "limit": "100663296"
    }))
    .unwrap();
    let text = refusal(&finding, Names::default());
    assert!(
        text.contains("This move is 109.1 MB, and a move carries up to 100.7 MB."),
        "{text}"
    );
}

#[test]
fn sending_counts_in_the_unit_of_the_total() {
    assert_eq!(sending(12_000_000, 40_000_000), "Sending 12 of 40 MB");
    assert_eq!(sending(0, 40_000_000), "Sending 0 of 40 MB");
    assert_eq!(sending(500, 40_000_000), "Sending 500 bytes of 40 MB");
}

#[test]
fn a_phase_has_its_words() {
    assert_eq!(phase(&MovePhase::Packing, "Linux box"), "Packing the work");
    assert_eq!(
        phase(&MovePhase::Unpacking, "Linux box"),
        "Setting it up on Linux box"
    );
}

#[test]
fn the_record_and_the_arrival_say_where_and_when() {
    assert_eq!(
        record("Linux box", Some("5m ago")),
        "Moved to Linux box, 5m ago"
    );
    assert_eq!(record("Linux box", None), "Moved to Linux box.");
    assert_eq!(
        arrived("Mac Studio", Some("just now")),
        "Moved here from Mac Studio, just now"
    );
    assert_eq!(arrived("Mac Studio", None), "Moved here from Mac Studio");
    assert_eq!(
        unfinished("Linux box"),
        "A move to Linux box didn't finish."
    );
}

#[test]
fn pointers_left_by_an_arrival_name_the_server_the_project_names() {
    let said = |subject: Option<&str>| {
        let value = serde_json::json!({"kind": "lfs_pointers", "subject": subject});
        warning(&serde_json::from_value(value).unwrap(), Names::default())
    };
    assert_eq!(said(None), MOVE_WARNING_LFS_POINTERS);
    assert!(
        said(Some("files.example.invalid"))
            .contains(".lfsconfig names files.example.invalid as their server"),
        "{}",
        said(Some("files.example.invalid"))
    );
}

#[test]
fn a_time_is_said_in_the_largest_unit_that_fits() {
    assert_eq!(ago(100.0, 130.0), "just now");
    assert_eq!(ago(0.0, 300.0), "5m ago");
    assert_eq!(ago(0.0, 7_200.0), "2h ago");
    assert_eq!(ago(0.0, 200_000.0), "2d 7h ago");
    assert_eq!(ago(500.0, 100.0), "just now");
}
