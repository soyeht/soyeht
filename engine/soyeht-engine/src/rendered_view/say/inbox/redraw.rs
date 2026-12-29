//! A program that draws only what changed leaves its input line out of what a look replays, once
//! it wrote more than that since it last drew its whole screen. At another size it draws all of it
//! again, so one that waits is given a row less, and its row back.

use crate::{core::Core, errors, terminal_sizes::resize_request};
use soyeht_ptyd::wire::Request;
use std::time::Duration;

/// How long the program has one row less: enough for it to read the size.
const SMALLER_FOR: Duration = Duration::from_millis(100);

/// Has the program of `pane_id` draw its whole screen again, when a look, which reads its output
/// `from` there on, does not reach the last time it did: once for what a look replays, at most.
pub(super) fn ask(core: &mut Core, pane_id: &str, from: u64) {
    let Some(running) = core.panes.get(pane_id) else {
        return;
    };
    let next = running.screen.next_offset();
    let asked = core.rendered_views().inbox.redrawn.get(pane_id).copied();
    if from <= asked.unwrap_or(0).max(running.stored.sequence_base) {
        return;
    }
    let Some(Request::Resize {
        instance_id,
        cols,
        rows,
        ..
    }) = resize_request(&running.stored, running).filter(|_| running.stored.pane.rows > 1)
    else {
        return;
    };
    let redrawn = &mut core.rendered_views_mut().inbox.redrawn;
    redrawn.insert(pane_id.to_owned(), next);
    // The pane keeps its size, so nobody is told of this one.
    core.send_later(Request::Resize {
        instance_id,
        cols,
        rows: rows - 1,
        read_through: None,
    });
    let pane = pane_id.to_owned();
    let spawned = core.spawn_prompt_background(
        format!("view.redraw:{pane_id}"),
        || {
            std::thread::sleep(SMALLER_FOR);
            Ok(())
        },
        move |core, _| {
            give_back(core, &pane);
            Ok(())
        },
        |_| true,
    );
    if spawned.is_err() {
        give_back(core, pane_id);
    }
    errors::log_if_failed("engine.terminal_redraw_failed", spawned);
}

/// Gives the terminal the size its pane has by now.
fn give_back(core: &mut Core, pane_id: &str) {
    let saved = core.panes.get(pane_id).map(|pane| pane.stored.clone());
    if let Some(saved) = saved {
        core.send_size(pane_id, &saved);
    }
}
