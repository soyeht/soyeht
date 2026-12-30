//! The popover of the composer's send button when it is right-clicked: the ready harnesses to
//! race the prompt on, and the button that starts the race (contract 30).

use super::{
    cards::Role,
    harness_menu::not_listed,
    menus,
    switch_popover::action_pill,
    ui::{column, id},
};
use crate::{
    theme::{Palette, layout, pane_interior, space},
    workbench::Workbench,
};
use gpui::{AnyElement, Context, Div, prelude::*, px};
use soyeht_client::race;
use soyeht_protocol::client_policy::{RACE_MAX_HARNESSES, RACE_MIN_HARNESSES};

/// The body of the race popover of `pane_id`.
pub(super) fn popover(
    workbench: &Workbench,
    pane_id: &str,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> Div {
    let Some((prompt, chosen)) = workbench.race.choices(pane_id) else {
        return column();
    };
    let candidates = race::candidates(workbench.state.harnesses());
    let selected = race::selected(&candidates, chosen);
    let rows: Vec<AnyElement> = candidates
        .iter()
        .map(|harness| {
            let picked = chosen.contains(&harness.id);
            let full = !picked && selected.len() >= race::most_harnesses();
            let harness_id = harness.id.clone();
            let row = menus::choice(
                palette,
                &format!("race-{}", harness.id),
                harness.name.clone(),
                picked,
            )
            .when(full, |row| row.opacity(pane_interior::DISABLED_OPACITY));
            menus::on_pick(row, cx, move |this, cx| {
                let ready: Vec<&str> = race::candidates(this.state.harnesses())
                    .into_iter()
                    .map(|h| h.id.as_str())
                    .collect();
                this.race.toggle(&harness_id, &ready);
                cx.notify();
            })
        })
        .collect();
    let list = workbench.state.harness_list(None);
    let unlisted = not_listed(list, palette, "retry-race-harnesses", cx);
    let few = unlisted.is_none()
        && candidates.len() < usize::try_from(RACE_MIN_HARNESSES).unwrap_or(usize::MAX);
    let connected = workbench.state.connection == soyeht_client::Connection::Connected;
    let ready = connected && race::can_start(prompt, selected.len());
    let label = race::label(prompt);
    let pane = pane_id.to_owned();
    column()
        .w(px(layout::HARNESS_PICKER_WIDTH))
        .gap(px(space::X4))
        .child(menus::heading(palette, "Race this prompt"))
        .child(menus::note(palette, label))
        .child(menus::note(
            palette,
            format!(
                "Pick {RACE_MIN_HARNESSES} to {RACE_MAX_HARNESSES} harnesses. Each works on it side by side in its own worktree, and you keep the one you like."
            ),
        ))
        .children(unlisted)
        .children(menus::prompt_note(palette, prompt))
        .when(few, |body| {
            body.child(menus::note(
                palette,
                format!("Fewer than {RACE_MIN_HARNESSES} harnesses are installed and ready."),
            ))
        })
        .child(menus::list(rows))
        .child(action_pill(
            id("race-start", pane_id),
            Role::Primary,
            ready,
            "Start race".to_owned(),
            palette,
            cx,
            move |this, _, cx| this.start_race(&pane, cx),
        ))
}
