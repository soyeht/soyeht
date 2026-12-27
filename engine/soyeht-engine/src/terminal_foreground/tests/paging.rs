//! Paging, truncation, rotation, and backward clock jumps in foreground scans.

use super::*;
use std::time::Duration;

fn opencode(pid: u32) -> Vec<Program> {
    vec![program(pid, "/nowhere/bin/opencode", &["opencode"])]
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
