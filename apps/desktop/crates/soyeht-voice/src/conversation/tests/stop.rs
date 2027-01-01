//! What the person's stop asks of the engine for words whose turn has not begun.

use super::*;

/// The person said "read it", which the engine took as `taken` when it answered.
fn spoke(taken: Option<&str>) -> (Conversation, Rc<RefCell<Probe>>) {
    let (mut conversation, probe) = talking_started();
    probe.borrow_mut().outputs = vec![turn("read it")];
    conversation.observe(look(&[], None));
    if let Some(prompt) = taken {
        conversation.turn_taken("read it", prompt);
    }
    (conversation, probe)
}

/// The person stops while the pane is as `now` says.
fn stop(
    (conversation, probe): &mut (Conversation, Rc<RefCell<Probe>>),
    now: Look<'_>,
) -> Vec<Step> {
    probe.borrow_mut().outputs = vec![LoopOutput::CancelReply];
    conversation.observe(now)
}

fn taken_out() -> [Step; 1] {
    [Step::Remove("p2".into())]
}

#[test]
fn words_that_wait_when_stopped_are_taken_out_alone_whatever_turn_runs() {
    for active in [None, Some("other")] {
        let mut said = spoke(Some("p2"));
        assert_eq!(stop(&mut said, look(&[], active)), taken_out());
        // They are answered for: the next stop is for the turn that runs, if one does.
        let next = active.map(|_| Step::Cancel);
        assert_eq!(stop(&mut said, look(&[], active)), Vec::from_iter(next));
    }
}

#[test]
fn words_stopped_on_their_way_or_in_their_turn_are_cancelled() {
    assert_eq!(stop(&mut spoke(None), look(&[], None)), [Step::Cancel]);
    let begun = stop(&mut spoke(Some("p2")), look(&[], Some("p2")));
    assert_eq!(begun, [Step::Cancel]);
    // Their turn ran and ended with no look at it: what runs now is another.
    let ran = [said("p2", "read it")];
    let after = stop(&mut spoke(Some("p2")), look(&ran, Some("other")));
    assert_eq!(after, [Step::Cancel]);
}

#[test]
fn a_turn_that_begins_as_its_stopped_words_are_taken_out_is_cancelled_once() {
    let mut said = spoke(Some("p2"));
    stop(&mut said, look(&[], None));
    let mut seen = |active| said.0.observe(look(&[], active));
    assert!(seen(Some("other")).is_empty());
    assert_eq!(seen(Some("p2")), [Step::Cancel]);
    assert!(seen(Some("p2")).is_empty());
    assert!(seen(None).is_empty());
}

#[test]
fn stopped_words_whose_removal_failed_go_on_until_the_next_stop() {
    let mut said = spoke(Some("p2"));
    stop(&mut said, look(&[], None));
    said.0.removal_failed("p2");
    assert_eq!(stop(&mut said, look(&[], None)), taken_out());
    said.0.removal_failed("p2");
    assert!(said.0.observe(look(&[], Some("p2"))).is_empty());
}

#[test]
fn stopped_words_the_engine_took_waited_while_another_turn_began_unnamed() {
    let mut said = spoke(Some("p2"));
    said.0.observe(look(&[], Some("p1")));
    assert_eq!(stop(&mut said, look(&[], None)), taken_out());
}

#[test]
fn stopping_two_queued_turns_tracks_both_until_cancelled_or_failed() {
    let mut pair = talking_started();
    pair.1.borrow_mut().outputs = vec![turn("first"), turn("second")];
    pair.0.observe(look(&[], None));
    pair.0.turn_taken("first", "p2");
    pair.0.turn_taken("second", "p3");
    assert_eq!(
        stop(&mut pair, look(&[], Some("p1"))),
        [Step::Remove("p3".into())]
    );
    assert_eq!(
        stop(&mut pair, look(&[], Some("p1"))),
        [Step::Remove("p2".into())]
    );
    assert_eq!(pair.0.observe(look(&[], Some("p3"))), [Step::Cancel]);
    pair.0.removal_failed("p2");
    assert_eq!(
        stop(&mut pair, look(&[], Some("p1"))),
        [Step::Remove("p2".into())]
    );
}
