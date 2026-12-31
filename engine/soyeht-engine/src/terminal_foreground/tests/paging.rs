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
    let mut rig = Rig::new();
    let (human, mut rx) = crate::test_panes::handshaken_connection(&mut rig.core);
    rig.core.clients.get_mut(&human).unwrap().events = true;
    let (pane_a, inst_a) = rig.terminal("alpha");
    let (pane_b, inst_b) = rig.terminal("beta");
    let features = vec![
        FEATURE_FOREGROUND.into(),
        soyeht_ptyd::wire::FEATURE_GUARDED_INPUT.into(),
    ];
    rig.core
        .link_supervisor(Box::new(Featured(rig.programs.answering(), features)));
    note_shell(&mut rig.core, &pane_a, &inst_a, Some("/fake/zsh"));
    note_shell(&mut rig.core, &pane_b, &inst_b, Some("/fake/zsh"));

    let codex_id = soyeht_protocol::readiness::HARNESSES[1].id;
    let codex_name = crate::agents::naming::builtin_label(codex_id).unwrap();
    let harness = TerminalHarness {
        id: codex_id.into(),
        name: codex_name.into(),
        version: None,
    };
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

    let scan_of = |number, pane: &str, instance_id, harness, shell: (&str, (u32, u32))| Scanned {
        number,
        whole: false,
        found: vec![Found {
            pane_id: pane.into(),
            instance_id,
            harness,
            packaged: None,
        }],
        retry: Vec::new(),
        last_answered: None,
        probed_shells: vec![(shell.0.into(), Some(shell.1))],
    };
    let number = rig.core.terminal_status_mut().number_read();
    let scan = scan_of(number, &pane_a, inst_a, None, ("/fake/zsh", (5, 9)));
    tells_busy(&mut rig.core, scan, &pane_a);

    // Overtaken scan: take_front returns false, yet probing pane_b's shell still notifies it.
    note_shell(&mut rig.core, &pane_b, &inst_b, Some("/fake/bash"));
    let stale = rig.core.terminal_status_mut().number_read();
    let newer = rig.core.terminal_status_mut().number_read();
    terminal_status::take_front(&mut rig.core, &pane_b, &inst_b, newer, Some(front)).unwrap();
    let running = Some((harness, front));
    let overtaken = scan_of(stale, &pane_b, inst_b, running, ("/fake/bash", (5, 3)));
    tells_busy(&mut rig.core, overtaken, &pane_b);
    rig.finish();
}
