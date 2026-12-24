//! The `alone` section of `contracts/vectors/move.json`, but for its carrier cases (the carrier's
//! tests) and its paused sheets (the held move's).

use super::*;
use crate::testing::vector;
use serde_json::json;

/// Asserts that a person is offered what the vector's `case` says.
pub(in super::super) fn assert_offers(offered: &[Action], case: &Value) {
    let words: Vec<_> = offered
        .iter()
        .map(|action| match action {
            Action::Finish => "finish",
            Action::CancelMove => "cancel",
            Action::Force => "force",
        })
        .collect();
    assert_eq!(json!(words), case["offers"], "{case}");
}

#[test]
fn a_move_offers_what_the_vector_says_for_every_state_and_reach() {
    let vector = vector("move");
    let cases = vector["alone"]["offers"].as_array().unwrap();
    assert!(cases.len() >= 18);
    for case in cases {
        let side = serde_json::from_value(case["side"].clone()).unwrap();
        let state = serde_json::from_value(case["state"].clone()).unwrap();
        let flag = |key: &str| case[key].as_bool().unwrap();
        let offered = offers(&side, &state, flag("reaches"), flag("answers"));
        assert_offers(offered, case);
    }
}

#[test]
fn a_refused_release_says_when_it_can_be_done() {
    let vector = vector("move");
    for case in vector["alone"]["leftOfLease"].as_array().unwrap() {
        let now = 10_000.0;
        let at = case["sinceCommitSec"].as_f64().map(|since| now - since);
        let said = releases_in(at, now, case["source"].as_str().unwrap());
        assert_eq!(said, case["text"], "{case}");
    }
}
