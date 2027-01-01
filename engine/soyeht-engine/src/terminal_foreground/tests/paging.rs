//! Paging, truncation, rotation, and backward clock jumps in foreground scans.

use super::*;
use std::time::Duration;

fn opencode(pid: u32) -> Vec<Program> {
    vec![program(pid, "/nowhere/bin/opencode", &["opencode"])]
}

/// The second harness is in front of `pane` and reports `state`.
pub(crate) fn second_reports(core: &mut Core, pane: &str, instance: &str, state: &str) -> Front {
    let front = Front {
        pid: 72,
        reports_as: Some("codex"),
        asks_first: false,
        through_shell: false,
    };
    let read = core.terminal_status_mut().number_read();
    terminal_status::take_front(core, pane, instance, read, Some(front)).unwrap();
    terminal_status::tests::tell(core, pane, &[&format!("state={state}:app=codex")]);
    front
}

fn zsh() -> Vec<Program> {
    vec![program(1, "/bin/zsh", &["-zsh"])]
}

fn guarded_rig() -> (Rig, outbox::Receiver) {
    let mut rig = Rig::new();
    let (human, rx) = crate::test_panes::handshaken_connection(&mut rig.core);
    rig.core.clients.get_mut(&human).unwrap().events = true;
    let features = vec![
        FEATURE_FOREGROUND.into(),
        soyeht_ptyd::wire::FEATURE_GUARDED_INPUT.into(),
    ];
    rig.core
        .link_supervisor(Box::new(Featured(rig.programs.answering(), features)));
    (rig, rx)
}

fn second_harness() -> TerminalHarness {
    let id = soyeht_protocol::readiness::HARNESSES[1].id;
    let name = crate::agents::naming::builtin_label(id).unwrap();
    TerminalHarness {
        id: id.into(),
        name: name.into(),
        version: None,
    }
}

fn single_scan(
    number: u64,
    pane_id: &str,
    instance_id: String,
    harness: Option<(TerminalHarness, Front)>,
    probed_shells: Vec<(String, Option<(u32, u32)>)>,
) -> Scanned {
    Scanned {
        number,
        started_ms: 0,
        whole: false,
        found: vec![Found {
            pane_id: pane_id.into(),
            instance_id,
            harness,
            packaged: None,
        }],
        retry: Vec::new(),
        last_answered: None,
        probed_shells,
    }
}

#[test]
fn a_backward_clock_jump_does_not_freeze_foreground_scans_or_freshness() {
    let (mut rig, pane, instance) = Rig::scanned(opencode(12));
    assert!(rig.harness_of(&pane).is_some());
    assert_eq!(rig.programs.asked(), 1);

    rig.advance(-60_000);
    rig.programs.set(&instance, zsh());
    rig.core.foreground_mut().note_output(&pane);
    let mut next = Next::default();
    rig.core.foreground_due(&mut next, rig.core.now_ms());
    assert_eq!(next.soonest(), Some(Duration::ZERO));
    rig.core.advance_foreground().unwrap();
    assert_eq!(rig.programs.asked(), 2);
    assert_eq!(rig.harness_of(&pane), None);

    let sender = rig.agent_binding("chief");
    rig.advance(-60_000);
    rig.agent_list(&sender);
    assert_eq!(rig.programs.asked(), 3);
    rig.finish();
}

#[test]
fn truncated_and_omitted_panes_keep_their_mark_while_gone_panes_do_not_spin() {
    let mut rig = Rig::new();
    rig.watch();
    let (first, first_inst) = rig.terminal("a-first");
    let (second, second_inst) = rig.terminal("b-second");
    rig.programs.set(&first_inst, opencode(10));
    rig.programs.set(&second_inst, opencode(11));
    rig.core.foreground_mut().note_output(&first);
    rig.core.foreground_mut().note_output(&second);
    rig.core.advance_foreground().unwrap();
    assert!(rig.harness_of(&first).is_some() && rig.harness_of(&second).is_some());

    // First is truncated with no harness; second is omitted after it for want of room.
    rig.programs.set(&first_inst, Vec::new());
    rig.programs
        .truncated
        .lock()
        .unwrap()
        .push(first_inst.clone());
    rig.programs
        .by_instance
        .lock()
        .unwrap()
        .retain(|(id, _)| id != &second_inst);
    rig.core.foreground_mut().note_output(&first);
    rig.core.foreground_mut().note_output(&second);
    rig.advance(INTERVAL_MS);
    rig.core.advance_foreground().unwrap();
    assert!(rig.core.foreground().printed.contains(&first));
    assert!(rig.core.foreground().printed.contains(&second));

    // Room returns: both are scanned and cleared.
    rig.programs.truncated.lock().unwrap().clear();
    rig.programs.set(&first_inst, zsh());
    rig.programs.set(&second_inst, zsh());
    rig.advance(INTERVAL_MS);
    rig.core.advance_foreground().unwrap();
    assert_eq!(
        (rig.harness_of(&first), rig.harness_of(&second)),
        (None, None)
    );
    assert!(rig.core.foreground().printed.is_empty());

    // A gone process with no truncation is not re-marked forever.
    rig.programs
        .by_instance
        .lock()
        .unwrap()
        .retain(|(id, _)| id != &first_inst);
    rig.rescan(&first);
    assert!(!rig.core.foreground().printed.contains(&first));
    rig.finish();
}

#[test]
fn more_than_max_foreground_panes_all_get_scanned_and_keep_marks() {
    let mut rig = Rig::new();
    rig.watch();
    let total = MAX_FOREGROUND + 5;
    let mut panes = Vec::with_capacity(total);
    for idx in 0..total {
        let (pane, inst) = rig.terminal(&format!("p-{idx:04}"));
        rig.programs.set(&inst, opencode(100 + idx as u32));
        rig.core.foreground_mut().note_output(&pane);
        panes.push((pane, inst));
    }

    rig.core.advance_foreground().unwrap();
    assert_eq!(rig.core.foreground().printed.len(), 5);
    // Even if every pane prints again before the next scan, rotation reaches the tail panes.
    for (pane, _) in &panes {
        rig.core.foreground_mut().note_output(pane);
    }
    rig.advance(INTERVAL_MS);
    rig.core.advance_foreground().unwrap();
    assert!(panes.iter().all(|(pane, _)| rig.harness_of(pane).is_some()));

    // Without further output, the remaining 5 marked panes drain on the next scan.
    assert_eq!(rig.core.foreground().printed.len(), 5);
    rig.advance(INTERVAL_MS);
    rig.core.advance_foreground().unwrap();
    assert!(rig.core.foreground().printed.is_empty());
    rig.finish();
}

#[test]
fn dead_pane_with_unprobed_shell_does_not_bypass_fresh_scan_cache() {
    let mut rig = Rig::new();
    let sender = rig.agent_binding("chief");
    let (_live, live_inst) = rig.terminal("live");
    let (dead, dead_inst) = rig.terminal("dead");
    rig.programs.set(&live_inst, opencode(10));
    note_shell(&mut rig.core, &dead, &dead_inst, Some("/nowhere/bash"));
    rig.core.panes.get_mut(&dead).unwrap().stored.pane.state = PaneState::Dead;

    rig.agent_list(&sender);
    assert_eq!(rig.programs.asked(), 1);
    rig.agent_list(&sender);
    assert_eq!(rig.programs.asked(), 1);
    rig.finish();
}

#[test]
fn probing_shared_shell_wakes_other_waiting_pane_and_overtaken_scan() {
    let (mut rig, mut rx) = guarded_rig();
    let (pane_a, inst_a) = rig.terminal("alpha");
    let (pane_b, inst_b) = rig.terminal("beta");
    note_shell(&mut rig.core, &pane_a, &inst_a, Some("/fake/zsh"));
    note_shell(&mut rig.core, &pane_b, &inst_b, Some("/fake/zsh"));

    let harness = second_harness();
    rig.core
        .set_terminal_harness(&pane_b, Some(harness.clone()))
        .unwrap();
    let front = second_reports(&mut rig.core, &pane_b, &inst_b, "working");

    let sender = rig.agent_binding("chief");
    let params = json!({"targetPaneId": pane_b, "text": "hello", "idempotencyKey": "k-1"});
    let sent = rig
        .core
        .agent_peer_method(&sender, method::AGENT_MESSAGE, &params)
        .unwrap();
    assert_eq!(sent["reason"], "unverified");
    crate::test_panes::notifications(&mut rx);

    let used = rig.core.supervisor().unwrap();
    let mut tells_busy = |core: &mut Core, scan: Scanned, scanned: &String| {
        core.finish_foreground(&used, Ok(scan), std::slice::from_ref(scanned))
            .unwrap();
        let reasons: Vec<Value> = crate::test_panes::notifications(&mut rx)
            .into_iter()
            .filter(|(name, event)| name == "pane.message" && event["paneId"] == pane_b)
            .map(|(_, event)| event["message"]["reason"].clone())
            .collect();
        assert_eq!(reasons, ["busy"]);
    };

    let number = rig.core.terminal_status_mut().number_read();
    let scan = single_scan(
        number,
        &pane_a,
        inst_a,
        None,
        vec![("/fake/zsh".into(), Some((5, 9)))],
    );
    tells_busy(&mut rig.core, scan, &pane_a);

    // Overtaken scan: take_front returns false, yet probing pane_b's shell still notifies it.
    note_shell(&mut rig.core, &pane_b, &inst_b, Some("/fake/bash"));
    let stale = rig.core.terminal_status_mut().number_read();
    let newer = rig.core.terminal_status_mut().number_read();
    terminal_status::take_front(&mut rig.core, &pane_b, &inst_b, newer, Some(front)).unwrap();
    let running = Some((harness, front));
    let overtaken = single_scan(
        stale,
        &pane_b,
        inst_b,
        running,
        vec![("/fake/bash".into(), Some((5, 3)))],
    );
    tells_busy(&mut rig.core, overtaken, &pane_b);
    rig.finish();
}

#[test]
fn a_scan_is_as_fresh_as_its_start_and_not_while_another_pane_printed() {
    let mut rig = Rig::new();
    rig.watch();
    let sender = rig.agent_binding("chief");
    let (pane_a, inst_a) = rig.terminal("a-pane");
    let (pane_b, inst_b) = rig.terminal("b-pane");
    rig.programs.set(&inst_a, zsh());
    rig.programs.set(&inst_b, zsh());

    // Pane A prints; while A's whole scan is in flight, pane B starts a harness and prints.
    rig.core.foreground_mut().note_output(&pane_a);
    let only_a = BTreeSet::from([pane_a.clone()]);
    let targets = rig.core.foreground_targets(Some(&only_a)).unwrap();
    let scan = rig.core.start_scan(targets, true).unwrap().unwrap();
    let used = scan.supervisor.clone();
    rig.programs.set(&inst_b, opencode(21));
    rig.core.foreground_mut().note_output(&pane_b);
    // Another request starts to read B, which takes its mark, and is not answered yet.
    let only_b = BTreeSet::from([pane_b.clone()]);
    let targets = rig.core.foreground_targets(Some(&only_b)).unwrap();
    let _in_flight = rig.core.start_scan(targets, false).unwrap().unwrap();
    let scanned = scan.run();
    rig.core
        .finish_foreground(&used, scanned, std::slice::from_ref(&pane_a))
        .unwrap();

    let listed = rig.agent_list(&sender);
    let items = listed["items"].as_array().unwrap();
    assert!(
        items.iter().any(|item| item["paneId"] == pane_b),
        "pane B must be scanned and listed: {listed}"
    );
    assert_eq!(rig.programs.asked(), 2);

    // A slow whole scan whose start time is already FRESH_MS old must not mark panes fresh.
    let targets = rig.core.foreground_targets(None).unwrap();
    let ids: Vec<String> = targets.iter().map(|t| t.pane_id.clone()).collect();
    let slow = rig.core.start_scan(targets, true).unwrap().unwrap();
    let used = slow.supervisor.clone();
    let scanned = slow.run();
    rig.advance(FRESH_MS);
    rig.core.finish_foreground(&used, scanned, &ids).unwrap();
    rig.programs.set(&inst_b, zsh());

    let listed = rig.agent_list(&sender);
    assert!(
        listed["items"].as_array().unwrap().is_empty(),
        "stale slow scan must not hide harness exit: {listed}"
    );
    assert_eq!(rig.programs.asked(), 4);

    // A terminal that prints all the time was read too: the next request asks nothing again.
    rig.advance(FRESH_MS);
    let targets = rig.core.foreground_targets(None).unwrap();
    let scan = rig.core.start_scan(targets, true).unwrap().unwrap();
    let used = scan.supervisor.clone();
    rig.core.foreground_mut().note_output(&pane_a);
    rig.core.finish_foreground(&used, scan.run(), &ids).unwrap();
    rig.agent_list(&sender);
    assert_eq!(rig.programs.asked(), 5);
    rig.finish();
}

#[test]
fn the_harness_is_known_before_its_status_and_the_reason_of_a_message() {
    let (mut rig, mut rx) = guarded_rig();
    let (pane, inst) = rig.terminal("worker");
    set_shell_for_test(&mut rig.core, &pane, "/bin/zsh", Some((5, 9)));

    let harness = second_harness();
    rig.core
        .set_terminal_harness(&pane, Some(harness.clone()))
        .unwrap();
    let sender = rig.agent_binding("chief");
    let params = json!({"targetPaneId": pane, "text": "hi", "idempotencyKey": "k-order"});
    rig.core
        .agent_peer_method(&sender, method::AGENT_MESSAGE, &params)
        .unwrap();
    rig.core.set_terminal_harness(&pane, None).unwrap();
    crate::test_panes::notifications(&mut rx);

    terminal_status::tests::tell(&mut rig.core, &pane, &["state=working:app=codex"]);
    let number = rig.core.terminal_status_mut().number_read();
    let front = Front {
        pid: 40,
        reports_as: Some("codex"),
        asks_first: false,
        through_shell: false,
    };
    let used = rig.core.supervisor().unwrap();
    let scanned = single_scan(
        number,
        &pane,
        inst.clone(),
        Some((harness, front)),
        Vec::new(),
    );
    rig.core
        .finish_foreground(&used, Ok(scanned), std::slice::from_ref(&pane))
        .unwrap();

    let works_without_harness = |event_name: &str, payload: &Value| {
        event_name == "pane.updated"
            && payload["pane"]["state"] == "working"
            && payload["pane"]["terminalHarness"].is_null()
    };
    let events = crate::test_panes::notifications(&mut rx);
    for (event_name, payload) in &events {
        assert!(!works_without_harness(event_name, payload), "{payload}");
        if event_name == "pane.message" && payload["paneId"] == pane {
            assert_eq!(
                payload["message"]["reason"], "busy",
                "bad reason: {payload}"
            );
        }
    }
    assert!(events.iter().any(|(n, p)| n == "pane.message"
        && p["paneId"] == pane
        && p["message"]["reason"] == "busy"));

    // It ends right after its status was told: both go at once, and so does the reason.
    let number = rig.core.terminal_status_mut().number_read();
    let scanned = single_scan(number, &pane, inst, None, Vec::new());
    rig.core
        .finish_foreground(&used, Ok(scanned), std::slice::from_ref(&pane))
        .unwrap();
    let events = crate::test_panes::notifications(&mut rx);
    assert!(events.iter().any(|(n, _)| n == "pane.updated"));
    for (event_name, payload) in &events {
        assert!(!works_without_harness(event_name, payload), "{payload}");
    }
    let reasons = events.iter().filter(|(name, _)| name == "pane.message");
    let reasons: Vec<&Value> = reasons
        .map(|(_, told)| &told["message"]["reason"])
        .collect();
    assert_eq!(reasons, ["not_running"]);
    rig.finish();
}

#[test]
fn every_shell_is_asked_before_an_answer_also_past_one_scan() {
    let mut rig = Rig::new();
    let sender = rig.agent_binding("chief");
    let total = MAX_FOREGROUND + 2;
    let mut last = (String::new(), String::new());
    for idx in 0..total {
        let (pane, inst) = rig.terminal(&format!("s-{idx:04}"));
        rig.programs.set(&inst, zsh());
        last = (pane, inst);
    }
    note_shell(&mut rig.core, &last.0, &last.1, Some("/nowhere/bash"));
    assert!(!shell::all_asked(&rig.core));

    rig.agent_list(&sender);
    assert!(shell::all_asked(&rig.core));
    rig.finish();
}
