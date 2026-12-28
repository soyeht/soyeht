use super::Submission;
use crate::{loops, new_agent::Blocker, race, testing::connected};
use soyeht_protocol::limits::PROMPT_BYTES;

#[test]
fn loops_race_and_composer_block_prompts_over_the_limit() {
    let fits = "a".repeat(PROMPT_BYTES);
    let long = "a".repeat(PROMPT_BYTES + 1);
    assert!(loops::can_apply(true, &fits));
    assert!(!loops::can_apply(true, &long));
    assert!(!loops::can_apply(false, &long));
    assert!(race::can_start(&fits, 2));
    assert!(!race::can_start(&long, 2));

    let mut state = connected(&[("a", "agent")]);
    assert_eq!(
        state.submit_prompt("a", &long, Vec::new()),
        Submission::Refused
    );
    assert_eq!(
        state.problem.as_deref(),
        Some(Blocker::PromptTooLong.explanation())
    );
    assert!(matches!(
        state.submit_prompt("a", &fits, Vec::new()),
        Submission::Send(_)
    ));
}
