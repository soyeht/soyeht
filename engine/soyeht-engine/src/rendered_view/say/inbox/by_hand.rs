//! What typing into a harness the person started does its own way: its state comes from what it
//! reports, and the program in front is read anew for each attempt (contract 29, H2 to H4).

use super::{
    super::{DeliveryMode, Stored, busy, start_stored},
    Confirm, TERMINAL_QUIET_MS, begin_run, drive_background, message_text, next_for, record,
    run_of,
};
use crate::{
    core::Core,
    dispatch::Outcome,
    errors,
    offload::Offload,
    terminal_foreground::{Scan, Scanned},
    terminal_status::{self, LiveReport},
    text_reduction,
};
use soyeht_store::terminal_messages::TerminalMessageState as State;
use std::{collections::BTreeSet, time::Duration};

/// How long the read of the program in front may take, the shell's version included.
const SCAN_TIMEOUT: Duration = Duration::from_secs(20);

/// What the harness in front of `pane_id` reports changed: `working` confirms the message typed
/// last (H4), and one that waits takes the next.
pub(crate) fn reported(core: &mut Core, pane_id: &str) {
    match terminal_status::live_report(core, pane_id) {
        Some(report) if report.state == LiveReport::Working => working(core, pane_id, report.pid),
        Some(report)
            if report.state == LiveReport::Idle
                && core.rendered_views().inbox.waiting.contains(pane_id) =>
        {
            super::try_type(core, pane_id);
        }
        _ => {}
    }
}

/// A hand-started harness reported `working` for `pid` (contract 29, H4).
fn working(core: &mut Core, pane_id: &str, pid: u32) {
    let inbox = &mut core.rendered_views_mut().inbox;
    if let Some(run) = inbox.typing.get_mut(pane_id)
        && run.by_hand_pid == Some(pid)
    {
        run.confirmed = true;
    }
    let typed_match = inbox
        .typed
        .get(pane_id)
        .is_some_and(|t| matches!(t.confirm, Confirm::Working { pid: p } if p == pid));
    if typed_match && let Some(typed) = inbox.typed.remove(pane_id) {
        record(core, &typed.id, State::Typed, State::Unconfirmed);
        return;
    }
    let late_match = inbox
        .late_confirm
        .get(pane_id)
        .is_some_and(|late| late.pid == pid);
    if late_match && let Some(late) = inbox.late_confirm.remove(pane_id) {
        record(core, &late.id, State::NeedsYou, State::Unconfirmed);
    }
}

/// Whether no input reached the pane for a while.
pub(in crate::rendered_view::say) fn quiet(core: &Core, pane_id: &str) -> bool {
    let now = core.now_ms();
    core.rendered_views()
        .inbox
        .last_input_ms
        .get(pane_id)
        .is_none_or(|&at| now >= at.saturating_add(TERMINAL_QUIET_MS))
}

/// How many inputs reached the pane.
pub(in crate::rendered_view::say) fn input_count(core: &Core, pane_id: &str) -> u64 {
    core.rendered_views()
        .inbox
        .inputs
        .get(pane_id)
        .copied()
        .unwrap_or(0)
}

/// What had been reported when the last Enter typed here was written.
pub(in crate::rendered_view::say) fn entered_report_at(core: &Core, pane_id: &str) -> u64 {
    core.rendered_views()
        .inbox
        .entered_report_at
        .get(pane_id)
        .copied()
        .unwrap_or(0)
}

fn harness_matches(core: &Core, pane_id: &str, expected_harness: &str) -> bool {
    core.panes
        .get(pane_id)
        .and_then(|running| running.stored.pane.terminal_harness.as_ref())
        .is_some_and(|h| text_reduction::name(&h.name) == expected_harness)
}

/// Starts a hand-started delivery attempt: reads the foreground anew off the Core lock, then
/// enters the shared look-paste-enter machine (contract 29, H2).
pub(super) fn try_type(core: &mut Core, pane_id: &str) {
    if !quiet(core, pane_id) || !idle_report_after_enter(core, pane_id) {
        return;
    }
    let Some((oldest, terminal)) = next_for(core, pane_id) else {
        return;
    };
    let expected_harness = oldest.accepted.recipient.harness.clone();
    if !harness_matches(core, pane_id, &expected_harness) {
        return;
    }
    let Some(scan) = scan(core, pane_id) else {
        return;
    };
    let used = scan.supervisor();
    let id = oldest.accepted.id.clone();
    let text = message_text(&oldest);
    begin_run(core, pane_id, &id, terminal);
    let pane = pane_id.to_owned();
    let msg_id = id.clone();
    let outcome = Outcome::Offload(Offload::new(
        "Terminal scan timed out",
        SCAN_TIMEOUT,
        move || scan.run(),
        move |core, scanned| {
            let front = scanned.as_ref().map_or(None, Scanned::only_front);
            core.finish_foreground(&used, scanned, std::slice::from_ref(&pane))?;
            let reported = terminal_status::live_report(core, &pane)
                .filter(|r| r.state == LiveReport::Idle && r.at > entered_report_at(core, &pane))
                .filter(|r| front.is_some_and(|front| front.pid == r.pid))
                .ok_or_else(busy)?;
            if !quiet(core, &pane) || !harness_matches(core, &pane, &expected_harness) {
                return Err(busy());
            }
            if let Some(run) = run_of(core, &pane, &msg_id) {
                run.by_hand_pid = Some(reported.pid);
            }
            let seen_non_idle = terminal_status::non_idle_changes(core, &pane);
            let stored = Stored {
                id: msg_id,
                pane_id: pane,
                text,
                expected_harness,
                mode: DeliveryMode::ByHand {
                    pid: reported.pid,
                    seen_non_idle,
                },
            };
            start_stored(core, stored)
        },
    ));
    drive_background(core, pane_id.to_owned(), id, Ok(outcome));
}

pub(super) fn idle_report_after_enter(core: &Core, pane_id: &str) -> bool {
    terminal_status::live_report(core, pane_id)
        .is_some_and(|r| r.state == LiveReport::Idle && r.at > entered_report_at(core, pane_id))
}

/// A read of the program in front of `pane_id`, to run off the Core lock.
pub(in crate::rendered_view::say) fn scan(core: &mut Core, pane_id: &str) -> Option<Scan> {
    let pane = BTreeSet::from([pane_id.to_owned()]);
    let scan = core
        .foreground_targets(Some(&pane))
        .and_then(|targets| match targets.is_empty() {
            true => Ok(None),
            false => core.start_scan(targets, false),
        });
    scan.unwrap_or_else(|error| {
        errors::log_if_failed("engine.terminal_message_scan_failed", Err(error));
        None
    })
}
