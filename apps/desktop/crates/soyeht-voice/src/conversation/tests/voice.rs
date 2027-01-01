//! Settings changes, read-aloud failures, reconnects and pending permissions/questions.

use super::*;

fn another_voice() -> SessionConfig {
    SessionConfig {
        voice_provider: Some("kokoro".into()),
        voice: Some("af_heart".into()),
        ..PLAIN.clone()
    }
}

/// A conversation by voice whose last spoken turn the engine refused.
fn refused() -> (Conversation, Rc<RefCell<Probe>>) {
    let (mut conversation, probe) = talking_started();
    probe.borrow_mut().outputs = vec![turn("hello")];
    conversation.observe(look(&[], None));
    conversation.turn_refused("hello");
    (conversation, probe)
}

#[test]
fn a_refusal_gives_way_to_the_failure_that_ends_the_voice_and_to_no_other() {
    let (mut conversation, probe) = refused();
    probe.borrow_mut().help = Some(Help::MicrophoneDenied);
    probe.borrow_mut().failure = Some("No microphone.".into());
    conversation.observe(look(&[], None));
    let said = conversation.notice().map(str::to_owned);
    assert_eq!(
        said.as_deref(),
        Some("The engine did not take what you said.")
    );
    assert_eq!(conversation.remedy_on(System::Windows), None);
    probe.borrow_mut().phase = None;
    conversation.observe(look(&[], None));
    assert_eq!(conversation.notice(), Some("No microphone."));
    assert!(conversation.remedy_on(System::Windows).is_some());
}

#[test]
fn a_refusal_gives_way_to_a_voice_that_cannot_start() {
    let (mut conversation, probe) = refused();
    probe.borrow_mut().refuse = Some("No microphone.".into());
    let config = &another_voice();
    conversation.observe(Look {
        config,
        ..look(&[], None)
    });
    assert_eq!(conversation.notice(), Some("No microphone."));
}

#[test]
fn a_newly_spoken_or_queued_turn_keeps_the_wait_when_an_earlier_turn_or_reconnect_lands() {
    // Path A: earlier turn finishes in the same tick as a newly spoken turn.
    let (mut conversation, probe) = talking_started();
    conversation.observe(look(&[], Some("p1")));
    probe.borrow_mut().outputs = vec![turn("follow up")];
    conversation.observe(look(&[], None));
    assert_eq!(probe.borrow().ended, 0);

    // Path A2: reconnect lands in the same tick as a newly spoken turn.
    let (mut conversation, probe) = talking_started();
    probe.borrow_mut().outputs = vec![turn("after reconnect")];
    conversation.observe(read_again(&[], None, 1));
    assert_eq!(probe.borrow().ended, 0);

    // Path B: turn queued while answering a permission/question stays pending when p1 ends.
    let (mut conversation, probe) = talking_started();
    probe.borrow_mut().outputs = vec![LoopOutput::CancelReply, turn("yes")];
    conversation.observe(Look {
        awaiting_answer: true,
        ..look(&[], Some("p1"))
    });
    conversation.observe(Look {
        queued_prompts: true,
        ..look(&[], None)
    });
    assert_eq!(probe.borrow().ended, 0);

    // The words that waited are taken out and nothing runs: the wait is over, once.
    probe.borrow_mut().outputs = vec![LoopOutput::CancelReply];
    conversation.observe(look(&[], None));
    conversation.observe(look(&[], None));
    assert_eq!(probe.borrow().ended, 1);
}

#[test]
fn ending_voice_clears_in_flight_turns_so_the_next_session_can_restart_and_cancel() {
    let (mut conversation, probe) = talking_started();
    probe.borrow_mut().outputs = vec![turn("check the build")];
    conversation.observe(look(&[], None));
    conversation.turn_taken("check the build", "p1");
    assert_eq!(conversation.toggle_voice(), [Step::Follow(false)]);
    started(&mut conversation, &[]);
    let other = another_voice();
    conversation.observe(Look {
        config: &other,
        ..look(&[], None)
    });
    assert_eq!(probe.borrow().made, 3);
    probe.borrow_mut().outputs = vec![LoopOutput::CancelReply];
    assert_eq!(conversation.observe(look(&[], Some("p2"))), [Step::Cancel]);
}

#[test]
fn a_voice_turn_that_starts_and_finishes_between_looks_ends_wait_and_allows_restart() {
    let (mut conversation, probe) = talking_started();
    probe.borrow_mut().outputs = vec![turn("run check")];
    conversation.observe(look(&[], None));
    conversation.turn_taken("run check", "p1");
    let done = [said("p1", "run check")];
    let other = another_voice();
    conversation.observe(Look {
        config: &other,
        ..look(&done, None)
    });
    assert_eq!(probe.borrow().ended, 1);
    assert_eq!(probe.borrow().made, 2);
}

#[test]
fn changing_settings_restarts_the_running_session_and_unchanged_settings_do_not() {
    let (mut conversation, probe) = talking_started();
    let other = another_voice();
    conversation.observe(look(&[], None));
    assert_eq!((probe.borrow().made, probe.borrow().stops), (1, 0));
    conversation.observe(Look {
        config: &other,
        ..look(&[], None)
    });
    assert_eq!((probe.borrow().made, probe.borrow().stops), (2, 1));
    assert_eq!(probe.borrow().config.as_ref(), Some(&other));
}

#[test]
fn a_failed_read_aloud_turns_the_speaker_button_off_so_the_next_press_retries() {
    let (mut conversation, probe) = talking();
    probe.borrow_mut().refuse = Some("This avatar has no voice chosen.".into());
    conversation.set_stage_shown(true);
    conversation.set_speak_replies(true);
    assert_eq!(conversation.observe(look(&[], None)), [Step::Follow(false)]);
    assert!(!conversation.speak_replies());
    assert_eq!(
        conversation.notice(),
        Some("This avatar has no voice chosen.")
    );
    // Async failure (e.g. speaker missing) also turns the button off.
    probe.borrow_mut().refuse = None;
    conversation.set_speak_replies(true);
    conversation.observe(unread(&[], None));
    conversation.observe(look(&[], None));
    assert!(conversation.speak_replies());
    {
        let mut probe = probe.borrow_mut();
        probe.phase = None;
        probe.failure = Some("There is no loudspeaker.".into());
    }
    assert_eq!(conversation.observe(look(&[], None)), [Step::Follow(false)]);
    assert!(!conversation.speak_replies());
}

#[test]
fn a_reconnect_before_the_active_prompt_ends_the_wait_and_clears_stale_spoken_turns() {
    let (mut conversation, probe) = talking_started();
    probe.borrow_mut().outputs = vec![turn("hello")];
    conversation.observe(look(&[], None));
    conversation.observe(read_again(&[], None, 1));
    assert_eq!(probe.borrow().ended, 1);
    probe.borrow_mut().outputs = vec![LoopOutput::CancelReply];
    assert!(conversation.observe(read_again(&[], None, 1)).is_empty());
}

#[test]
fn speaking_while_a_permission_or_question_waits_sends_words_and_never_cancels() {
    let (mut conversation, probe) = talking_started();
    let waiting = Look {
        awaiting_answer: true,
        ..look(&[], Some("p1"))
    };
    probe.borrow_mut().outputs = vec![LoopOutput::CancelReply, turn("yes")];
    assert_eq!(
        conversation.observe(waiting),
        [Step::Send {
            text: "yes".into(),
            spoken: "yes".into(),
        }]
    );
    // The active turn was not cancelled, so its reply is still spoken once answered.
    let later = [reply("m1", "Done now.", true)];
    conversation.observe(look(&later, Some("p1")));
    assert_eq!(heard_ids(&probe), ["m1"]);
    // The loop was told when awaiting_answer turned on and off.
    assert_eq!(probe.borrow().awaiting_answers, [true, false]);
}

#[test]
fn a_reconnect_while_a_prompt_waits_in_line_keeps_spoken_and_waits_for_it() {
    let (mut conversation, probe) = talking_started();
    probe.borrow_mut().outputs = vec![turn("deploy the app")];
    conversation.observe(look(&[], None));
    // Reconnect lands while active_prompt is None, but a prompt waits in the pane's queue.
    let queued = Look {
        queued_prompts: true,
        ..read_again(&[], None, 1)
    };
    conversation.observe(queued);
    assert_eq!(probe.borrow().ended, 0);
    // Spoken turn is still known: refusing it ends the wait and shows the refusal notice.
    conversation.turn_refused("deploy the app");
    assert_eq!(probe.borrow().ended, 1);
    assert_eq!(
        conversation.notice(),
        Some("The engine did not take what you said.")
    );

    // If the queued prompt disappears without starting, the wait ends and spoken is cleared.
    let (mut conversation, probe) = talking_started();
    probe.borrow_mut().outputs = vec![turn("deploy the app")];
    conversation.observe(look(&[], None));
    conversation.observe(Look {
        queued_prompts: true,
        ..read_again(&[], None, 1)
    });
    assert_eq!(probe.borrow().ended, 0);
    conversation.observe(read_again(&[], None, 1));
    assert_eq!(probe.borrow().ended, 1);
    conversation.turn_refused("deploy the app");
    assert_eq!(conversation.notice(), None);
}

#[test]
fn a_changed_setting_waits_for_rest_and_takes_a_finished_turn_before_restarting() {
    let (mut conversation, probe) = talking_started();
    let other = another_voice();
    // Not while the person speaks, words are recognized, a reply is waited for, or read.
    for busy_phase in [
        VoiceTurnPhase::Hearing,
        VoiceTurnPhase::Deciding,
        VoiceTurnPhase::Finalizing,
        VoiceTurnPhase::WaitingReply,
        VoiceTurnPhase::ProbingWait,
        VoiceTurnPhase::Playing,
        VoiceTurnPhase::Probing,
    ] {
        probe.borrow_mut().phase = Some(busy_phase);
        conversation.observe(Look {
            config: &other,
            ..look(&[], None)
        });
        assert_eq!(probe.borrow().made, 1, "restarted during {busy_phase:?}");
    }
    // An unpolled finished turn is taken before restarting, and the restart waits for its reply.
    probe.borrow_mut().phase = Some(VoiceTurnPhase::Waiting);
    probe.borrow_mut().outputs = vec![turn("finish this")];
    let steps = conversation.observe(Look {
        config: &other,
        ..look(&[], None)
    });
    assert_eq!(
        steps,
        [Step::Send {
            text: "finish this".into(),
            spoken: "finish this".into(),
        }]
    );
    assert_eq!(probe.borrow().made, 1);
    conversation.turn_taken("finish this", "p1");
    // Streaming reply is read to its end before restarting.
    let part1 = [reply("m1", "First part.", false)];
    conversation.observe(Look {
        config: &other,
        ..look(&part1, Some("p1"))
    });
    assert_eq!(probe.borrow().made, 1);
    let part2 = [reply("m1", "First part. Second part.", true)];
    conversation.observe(Look {
        config: &other,
        ..look(&part2, None)
    });
    assert_eq!(probe.borrow().made, 1);
    assert_eq!(heard_ids(&probe), ["m1", "m1"]);
    // Once at rest, the changed setting takes effect.
    conversation.observe(Look {
        config: &other,
        ..look(&part2, None)
    });
    assert_eq!((probe.borrow().made, probe.borrow().stops), (2, 1));
    assert_eq!(probe.borrow().config.as_ref(), Some(&other));
}
