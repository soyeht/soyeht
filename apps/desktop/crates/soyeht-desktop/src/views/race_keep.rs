//! "Keep this one" of a harness race (contract 30): the button on a pane of the race and the
//! question it asks under the header.

use super::{
    cards::{Role, button as button_row},
    pane_questions::close_question_strip,
    ui::{hint, id, pressable},
};
use crate::{theme::type_scale, workbench::Workbench};
use gpui::{AnyElement, Context, IntoElement, StatefulInteractiveElement, Styled, px};
use soyeht_client::{Connection, pane_close::Closing};
use soyeht_protocol::Pane;

/// The question "Keep this one" asks, in a line under the header, while it waits for the
/// answer. It names what happens to the other panes of the race.
pub(super) fn question(
    workbench: &mut Workbench,
    pane_id: &str,
    cx: &mut Context<Workbench>,
) -> Option<AnyElement> {
    let palette = workbench.theme.palette();
    workbench.race.is_asking_about(pane_id).then_some(())?;
    let Some(plan) = workbench.state.race_keep_plan(pane_id) else {
        // The race ended meanwhile: there is nothing to ask.
        workbench.race.answered();
        return None;
    };
    // Without a connection nothing can be cancelled: the question comes back with it.
    (workbench.state.connection == Connection::Connected).then_some(())?;
    let owner = pane_id.to_owned();
    Some(close_question_strip(
        &format!("race-keep-{pane_id}"),
        &Closing::Confirm {
            title: plan.question(),
            message: plan.detail().to_owned(),
            confirm_title: "Keep this one".to_owned(),
        },
        None,
        palette,
        cx,
        move |this, keep, cx| this.answer_keep_race(&owner, keep, cx),
    ))
}

/// "Keep this one", on each pane of a harness race that has another open pane.
pub(super) fn button(
    workbench: &mut Workbench,
    pane: &Pane,
    cx: &mut Context<Workbench>,
) -> Option<AnyElement> {
    let (pane_id, palette) = (pane.pane_id.as_str(), workbench.theme.palette());
    workbench.state.race_keep_plan(pane_id)?;
    let pane = pane_id.to_owned();
    let connected = workbench.state.connection == Connection::Connected;
    Some(
        pressable(
            button_row(
                id("race-keep", pane_id),
                Role::Primary,
                "Keep this one",
                palette,
            )
            .min_w_0()
            .truncate()
            .text_size(px(type_scale::SMALL))
            .tooltip(hint(
                "Keep this pane and close the other panes of the race",
                palette,
            )),
            connected,
            cx,
            move |this, cx| {
                this.race.ask_keep(&pane);
                cx.notify();
            },
        )
        .into_any_element(),
    )
}
