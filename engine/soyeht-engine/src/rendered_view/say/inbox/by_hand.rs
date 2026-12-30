//! What typing into a harness the person started does its own way: its state comes from what it
//! reports, and the program in front is read anew for each attempt (contract 29, H2 to H4).

use super::{
    super::{DeliveryMode, Stored, busy, start_stored},
    Confirm, TERMINAL_QUIET_MS, begin_run, drive_background, next_for, paste, record, run_of,
};
use crate::{
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
    offload::Offload,
    terminal_foreground::{Front, Scan, Scanned},
    terminal_inbox,
    terminal_status::{self, LiveReport},
    text_reduction,
    tick_due::within_ms,
};
use soyeht_store::terminal_messages::TerminalMessageState as State;
use std::{collections::BTreeSet, time::Duration};

/// How long the read of the program in front may take, the shell's version included.
const SCAN_TIMEOUT: Duration = Duration::from_secs(20);

/// What the harness in front of `pane_id` reports changed: `working` confirms the message typed
/// last (H4), and one that waits takes the next.
pub(crate) fn reported(core: &mut Core, pane_id: &str) {
    let idle = passed(core, pane_id) == Some(LiveReport::Idle);
    if idle && super::has_waiting(core, pane_id) {
        super::try_type(core, pane_id);
    }
}

/// Follows the turns of `pane_id` through what is reported now, which more may follow, and says
/// what that is.
pub(crate) fn passed(core: &mut Core, pane_id: &str) -> Option<LiveReport> {
    let report = terminal_status::live_report(core, pane_id);
    let inbox = &mut core.rendered_views_mut().inbox;
    match &report {
        Some(report) if report.state == LiveReport::Working => {
            let (pid, began) = (report.pid, inbox.in_turn.insert(pane_id.to_owned()));
            working(core, pane_id, pid, began);
        }
        // A question is a part of the turn.
        Some(report) if report.state == LiveReport::Blocked => {}
        _ => {
            inbox.in_turn.remove(pane_id);
        }
    }
    report.map(|report| report.state)
}

/// A hand-started harness reported `working` for `pid` (contract 29, H4). One report tells of one
/// message, and of one the person pasted only when a turn `began` with it.
fn working(core: &mut Core, pane_id: &str, pid: u32, began: bool) {
    let inbox = &mut core.rendered_views_mut().inbox;
    if let Some(run) = inbox.typing.get_mut(pane_id)
        && run.typing
        && run.by_hand_pid == Some(pid)
    {
        run.confirmed = true;
        return;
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
        return;
    }
    if began && !super::told_by_hooks(core, pane_id) {
        paste::taken(core, pane_id, State::Unconfirmed);
    }
}

/// Whether no input reached the pane for a while.
pub(in crate::rendered_view::say) fn quiet(core: &Core, pane_id: &str) -> bool {
    let now = core.now_ms();
    core.rendered_views()
        .inbox
        .last_input_ms
        .get(pane_id)
        .is_none_or(|&at| !within_ms(now, at, TERMINAL_QUIET_MS))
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

/// Whether the harness of `pane_id` is the one a message was sent to.
pub(crate) fn harness_matches(core: &Core, pane_id: &str, expected_harness: &str) -> bool {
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
    let id = oldest.accepted.id.clone();
    let text = terminal_inbox::typed_text(core, &oldest);
    begin_run(core, pane_id, &id, terminal);
    let pane = pane_id.to_owned();
    let msg_id = id.clone();
    let outcome = with_front(pane_id, scan, move |core, front| {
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
    });
    drive_background(core, pane_id.to_owned(), id, Ok(outcome));
}

/// Runs `scan` of `pane_id` off the Core lock, takes in what it found, and goes on with `then`,
/// which is given the harness that was in front.
pub(super) fn with_front(
    pane_id: &str,
    scan: Scan,
    then: impl FnOnce(&mut Core, Option<Front>) -> Result<Outcome> + Send + 'static,
) -> Outcome {
    let (used, pane) = (scan.supervisor(), [pane_id.to_owned()]);
    Outcome::Offload(Offload::new(
        "Terminal scan timed out",
        SCAN_TIMEOUT,
        move || scan.run(),
        move |core, scanned| {
            let front = scanned.as_ref().map_or(None, Scanned::only_front);
            core.finish_foreground(&used, scanned, &pane)?;
            then(core, front)
        },
    ))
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
