use super::*;
use crate::{Event as ClientEvent, State, snapshot::Snapshot};
use serde_json::json;
use soyeht_protocol::{EventName, PowerPauseReason, PowerState, client_policy, setting};

fn status(state: PowerState, keep_awake: bool) -> PowerStatus {
    PowerStatus {
        keep_awake,
        state,
        paused_reason: None,
        release_at: None,
        lid_covered: true,
        battery_percent: None,
    }
}

fn loaded(status: PowerStatus, floor: i64) -> KeepAwake {
    let mut power = KeepAwake::default();
    power.apply(Event::Loaded { status, floor });
    power
}

fn body(command: &Command) -> serde_json::Value {
    let request = super::commands::change(command).unwrap();
    serde_json::to_value(request).unwrap()
}

#[test]
fn the_floors_are_the_choices_of_the_setting_and_never_on_battery_is_the_last() {
    assert_eq!(floors(), [10, 20, 30, 50, 100]);
    assert_eq!(floors().last(), Some(&NEVER_ON_BATTERY));
    assert_eq!(floor_label(20), "20%");
    assert_eq!(
        floor_label(NEVER_ON_BATTERY),
        client_policy::KEEP_AWAKE_BATTERY_FLOOR_ONLY
    );
}

#[test]
fn before_the_engine_answers_the_switch_is_off_and_cannot_be_moved() {
    let mut power = KeepAwake::default();
    let view = power.view();
    assert_eq!(
        (view.look, view.on, view.can_change, view.can_choose_floor),
        (Look::Off, false, false, false)
    );
    assert!(!view.loaded);
    assert_eq!(view.floor, 20, "the default of the setting");
    assert_eq!(power.ask(true), None);
    assert_eq!(power.choose_floor(50), None);
}

#[test]
fn the_switch_reads_on_while_the_lock_is_held() {
    let view = loaded(status(PowerState::Held, true), 20).view();
    assert_eq!(
        (view.look, view.on, view.busy, view.can_change),
        (Look::On, true, false, true)
    );
    assert_eq!(view.line, None);
    assert_eq!(view.lid_note, None, "the lid is covered");
}

#[test]
fn the_lid_note_is_said_only_while_held_and_not_covered() {
    let mut held = status(PowerState::Held, true);
    held.lid_covered = false;
    assert_eq!(
        loaded(held.clone(), 20).view().lid_note,
        Some(client_policy::KEEP_AWAKE_LID_NOTE)
    );
    let mut off = held;
    off.state = PowerState::Off;
    assert_eq!(loaded(off, 20).view().lid_note, None);
}

#[test]
fn the_battery_note_is_said_while_a_covered_lid_runs_on_a_battery() {
    let mut held = status(PowerState::Held, true);
    assert_eq!(
        loaded(held.clone(), 20).view().battery_note,
        None,
        "on mains power"
    );
    held.battery_percent = Some(80);
    assert_eq!(
        loaded(held, 20).view().battery_note,
        Some(client_policy::KEEP_AWAKE_BATTERY_NOTE)
    );
}

#[test]
fn a_pause_at_the_floor_says_the_charge_and_one_for_battery_only_says_so() {
    let mut paused = status(PowerState::Paused, true);
    paused.paused_reason = Some(PowerPauseReason::BatteryFloor);
    paused.battery_percent = Some(19);
    let view = loaded(paused.clone(), 20).view();
    assert_eq!(view.look, Look::Waiting);
    assert!(view.on, "it is still asked for, and holds again by itself");
    assert_eq!(view.line.as_deref(), Some("Paused: battery at 19%."));
    paused.battery_percent = None;
    assert_eq!(
        loaded(paused.clone(), 20).view().line,
        Some("Paused: battery at 20%.".into()),
        "with no reading, the floor"
    );
    paused.paused_reason = Some(PowerPauseReason::BatteryOnly);
    assert_eq!(
        loaded(paused, 100).view().line,
        Some(client_policy::KEEP_AWAKE_PAUSED_BATTERY_ONLY.to_owned())
    );
}

#[test]
fn a_pause_with_no_agent_working_is_quiet_and_an_unknown_or_missing_reason_says_nothing() {
    let mut idle = status(PowerState::Paused, true);
    idle.paused_reason = Some(PowerPauseReason::NoAgentWorking);
    let view = loaded(idle, 20).view();
    assert_eq!(
        (view.look, view.on, view.can_change),
        (Look::Off, true, true)
    );
    assert_eq!(
        view.line.as_deref(),
        Some(client_policy::KEEP_AWAKE_AGENT_IDLE)
    );

    let no_reason = loaded(status(PowerState::Paused, true), 20).view();
    assert_eq!(
        (no_reason.look, no_reason.on, no_reason.line),
        (Look::Waiting, true, None)
    );

    let future: PowerStatus = serde_json::from_value(json!({
        "keepAwake": true,
        "state": "paused",
        "pausedReason": "some-future-reason",
        "lidCovered": false
    }))
    .unwrap();
    let unknown = loaded(future, 20).view();
    assert_eq!(
        (unknown.look, unknown.on, unknown.line),
        (Look::Waiting, true, None)
    );
}

#[test]
fn a_failure_reads_as_asked_and_waiting_and_an_unsupported_system_still_lets_the_wish_go_off() {
    let failed = loaded(status(PowerState::Failed, true), 20).view();
    assert_eq!(
        (
            failed.look,
            failed.on,
            failed.can_change,
            failed.can_choose_floor
        ),
        (Look::Waiting, true, true, true),
        "the wish stands, and a press turns it off"
    );
    assert_eq!(
        failed.line,
        Some(client_policy::KEEP_AWAKE_FAILED.to_owned())
    );
    let unsupported = loaded(status(PowerState::Unsupported, false), 20).view();
    assert!(!unsupported.can_change, "nothing can be held here");
    assert!(!unsupported.can_choose_floor);
    assert_eq!(
        unsupported.line,
        Some(client_policy::KEEP_AWAKE_UNSUPPORTED.to_owned())
    );
    let mut asked = loaded(status(PowerState::Unsupported, true), 20);
    assert!(
        asked.view().can_change,
        "an existing wish can be turned off"
    );
    assert!(!asked.view().can_choose_floor);
    assert_eq!(asked.choose_floor(50), None);
    assert_eq!(asked.ask(false), Some(Command::SetKeepAwake(false, 1)));
}

#[test]
fn needs_approval_reads_as_waiting_with_its_explanation() {
    let mut waiting = status(PowerState::NeedsApproval, true);
    waiting.lid_covered = false;
    let view = loaded(waiting, 20).view();
    assert_eq!(
        (view.look, view.on, view.can_change, view.can_choose_floor),
        (Look::Waiting, true, true, true)
    );
    assert_eq!(
        view.line.as_deref(),
        Some(client_policy::KEEP_AWAKE_NEEDS_APPROVAL)
    );
}

#[test]
fn a_state_this_build_does_not_know_keeps_the_switch_in_reach() {
    let status: PowerStatus = serde_json::from_value(json!({
        "keepAwake": true, "state": "some-future-state", "lidCovered": false
    }))
    .unwrap();
    let view = loaded(status, 20).view();
    assert_eq!(
        (view.loaded, view.can_change, view.look, view.line),
        (true, true, Look::Waiting, None)
    );
}

#[test]
fn an_event_heard_while_the_state_was_being_read_is_not_overwritten_by_the_older_reply() {
    let mut power = KeepAwake::default();
    power.begin_load();
    power.changed(status(PowerState::Held, true));
    power.apply(Event::Loaded {
        status: status(PowerState::Off, false),
        floor: 20,
    });
    assert_eq!(power.view().look, Look::On, "the event is the newer word");
    power.setting_changed(setting::POWER_BATTERY_FLOOR_PERCENT, &json!(50));
    power.apply(Event::Loaded {
        status: status(PowerState::Held, true),
        floor: 20,
    });
    assert_eq!(power.view().floor, 50);
    power.begin_load();
    power.apply(Event::Loaded {
        status: status(PowerState::Off, false),
        floor: 30,
    });
    assert_eq!(
        (power.view().look, power.view().floor),
        (Look::Off, 30),
        "a new connection reads again and takes the answer"
    );
}

#[test]
fn a_settings_change_does_not_end_the_switch_wait_before_the_power_event() {
    let mut power = loaded(status(PowerState::Held, true), 20);
    power.ask(false);
    assert!(power.setting_changed(setting::POWER_KEEP_AWAKE, &json!(false)));
    let waiting = power.view();
    assert_eq!(
        (waiting.busy, waiting.on),
        (true, false),
        "must stay pending and not jump back while the lock is still held"
    );
    power.changed(status(PowerState::Off, false));
    let settled = power.view();
    assert_eq!(
        (settled.busy, settled.on, settled.look),
        (false, false, Look::Off)
    );
}

#[test]
fn a_fresh_status_after_reconnect_is_not_dropped_when_a_settings_change_arrived_first() {
    let mut power = loaded(status(PowerState::Off, false), 20);
    power.begin_load();
    assert!(power.setting_changed(setting::POWER_KEEP_AWAKE, &json!(true)));
    power.apply(Event::Loaded {
        status: status(PowerState::Held, true),
        floor: 30,
    });
    let view = power.view();
    assert_eq!((view.look, view.floor), (Look::On, 30));
}

#[test]
fn a_lost_connection_ends_a_wait_with_no_message() {
    let mut state = State::default();
    state.apply(ClientEvent::Connected(Snapshot::default()));
    state.apply(ClientEvent::KeepAwake(Event::Loaded {
        status: status(PowerState::Off, false),
        floor: 20,
    }));
    state.keep_awake.ask(true);
    state.apply(ClientEvent::Disconnected("gone".into()));
    let view = state.keep_awake.view();
    assert!(!view.busy);
    assert_eq!(
        view.line, None,
        "no 'could not keep awake' for a dropped line"
    );
}

#[test]
fn the_switch_is_pending_until_the_engine_answers() {
    let mut power = loaded(status(PowerState::Off, false), 20);
    assert_eq!(power.ask(true), Some(Command::SetKeepAwake(true, 1)));
    let waiting = power.view();
    assert_eq!(
        (waiting.on, waiting.busy, waiting.can_change),
        (true, true, false)
    );
    assert_eq!(
        power.ask(false),
        None,
        "a second press waits for the answer"
    );
    power.changed(status(PowerState::Held, true));
    let held = power.view();
    assert_eq!((held.busy, held.on, held.look), (false, true, Look::On));
}

#[test]
fn an_answer_or_a_refusal_ends_the_wait_and_the_switch_goes_back_to_the_engines_state() {
    for ending in [Event::Answered(1), Event::Refused(1)] {
        let mut power = loaded(status(PowerState::Off, false), 20);
        power.ask(true);
        power.apply(ending);
        let view = power.view();
        assert_eq!((view.busy, view.on), (false, false));
    }
}

#[test]
fn a_state_that_does_not_match_the_wait_leaves_it_pending() {
    let mut power = loaded(status(PowerState::Held, true), 20);
    power.ask(false);
    power.changed(status(PowerState::Held, true));
    assert!(
        power.view().busy,
        "a state from before the press is not its answer"
    );
}

#[test]
fn a_floor_is_chosen_from_the_choices_only_and_shown_at_once() {
    let mut power = loaded(status(PowerState::Off, false), 20);
    assert_eq!(power.choose_floor(35), None);
    assert_eq!(power.choose_floor(20), None, "it is the floor already");
    let Some(Command::SetBatteryFloor(50, version)) = power.choose_floor(50) else {
        panic!("expected SetBatteryFloor(50)");
    };
    assert_eq!(power.view().floor, 20, "shown once the engine has taken it");
    power.apply(Event::FloorSet(50, version));
    assert_eq!(power.view().floor, 50);
    assert!(power.setting_changed("power.batteryFloorPercent", &json!(30)));
    assert_eq!(power.view().floor, 30);
    assert!(!power.setting_changed("record.default", &json!(true)));
}

#[test]
fn a_late_floor_reply_does_not_overwrite_a_newer_floor() {
    let mut power = loaded(status(PowerState::Off, false), 20);
    let Some(Command::SetBatteryFloor(30, v1)) = power.choose_floor(30) else {
        panic!("expected first floor command");
    };
    assert!(power.setting_changed(setting::POWER_BATTERY_FLOOR_PERCENT, &json!(50)));
    power.apply(Event::FloorSet(30, v1));
    assert_eq!(power.view().floor, 50);
    let Some(Command::SetBatteryFloor(10, v2)) = power.choose_floor(10) else {
        panic!("expected second floor command");
    };
    power.apply(Event::FloorSet(10, v2));
    assert_eq!(power.view().floor, 10);
}

#[test]
fn a_first_switch_reply_does_not_clear_a_second_clicks_pending_state() {
    let mut power = loaded(status(PowerState::Off, false), 20);
    let Some(Command::SetKeepAwake(true, first)) = power.ask(true) else {
        panic!("expected first switch command");
    };
    power.changed(status(PowerState::Held, true));
    let Some(Command::SetKeepAwake(false, second)) = power.ask(false) else {
        panic!("expected second switch command");
    };
    power.apply(Event::Answered(first));
    let view = power.view();
    assert_eq!((view.busy, view.on, view.can_change), (true, false, false));
    power.apply(Event::Refused(first));
    assert!(power.view().busy);
    power.apply(Event::Answered(second));
    assert!(!power.view().busy);
}

#[test]
fn the_requests_are_settings_under_the_keys_the_engine_names() {
    let on = body(&Command::SetKeepAwake(true, 1));
    assert_eq!(on["method"], "settings.set");
    assert_eq!(on["params"]["key"], "power.keepAwake");
    assert_eq!(on["params"]["value"], json!(true));
    let floor = body(&Command::SetBatteryFloor(30, 1));
    assert_eq!(floor["params"]["key"], "power.batteryFloorPercent");
    assert_eq!(floor["params"]["value"], json!(30));
    assert!(super::commands::change(&Command::SetBatteryFloor(35, 1)).is_err());
    let status = serde_json::to_value(super::commands::status_request()).unwrap();
    assert_eq!(status["method"], "power.status");
}

#[test]
fn a_read_that_fails_is_silent_and_only_a_switch_refusal_ends_the_wait() {
    assert_eq!(Command::Load.failure(), None);
    assert!(Command::Load.failure_is_shown_in_place());
    assert_eq!(
        Command::SetKeepAwake(true, 7).failure(),
        Some(Event::Refused(7))
    );
    assert_eq!(
        Command::SetBatteryFloor(50, 1).failure(),
        None,
        "a refused battery floor change does not end the switch wait"
    );
    assert!(!Command::SetBatteryFloor(50, 1).failure_is_shown_in_place());
}

#[test]
fn the_replica_keeps_what_the_engine_loaded_sent_and_changed() {
    let mut state = State::default();
    state.apply(ClientEvent::Connected(Snapshot::default()));
    let load = state.apply(ClientEvent::KeepAwake(Event::Loaded {
        status: status(PowerState::Off, false),
        floor: 30,
    }));
    assert!(load.is_empty());
    assert_eq!(state.keep_awake.view().floor, 30);
    state.apply(ClientEvent::Notification {
        name: EventName::PowerChanged,
        params: serde_json::to_value(status(PowerState::Held, true)).unwrap(),
    });
    assert_eq!(state.keep_awake.view().look, Look::On);
    state.apply(ClientEvent::Notification {
        name: EventName::SettingsChanged,
        params: json!({
            "eventId": "1", "at": "2026-12-17T00:00:00Z",
            "key": "power.batteryFloorPercent", "value": 10
        }),
    });
    assert_eq!(state.keep_awake.view().floor, 10);
}

#[test]
fn every_connection_asks_for_the_state_again() {
    let mut state = State::default();
    let effects = state.apply(ClientEvent::Connected(Snapshot::default()));
    let loads: Vec<_> = effects
        .iter()
        .flat_map(crate::Effect::commands)
        .filter(|command| matches!(command, crate::Command::KeepAwake(Command::Load)))
        .collect();
    assert_eq!(loads.len(), 1);
}
