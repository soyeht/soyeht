//! The rows of the two harness pickers, the "+" menu that opens an agent and the composer chip
//! that switches one, laid out as the Mac's `AgentHarnessPicker` does: the harnesses installed
//! on this machine in groups by readiness, each with how ready it is on a second line, then
//! every other one under a collapsed "More agents" entry. A harness that cannot start is
//! listed there, dimmed, and does nothing when pressed.

use super::{
    cards::Role,
    menus,
    sheet::role_button,
    switch_popover::warning_row,
    ui::{OwnPress, icon},
};
use crate::{
    assets::Icon,
    theme::{Palette, desktop, space},
    workbench::Workbench,
};
use gpui::{AnyElement, ClickEvent, Context, Div, IntoElement, div, prelude::*, px};
use soyeht_client::{
    HarnessList,
    harness_picker::{self, Group, MORE_TITLE},
};
use soyeht_protocol::{HarnessInfo, client_policy};
use std::rc::Rc;

/// What picking the harness `id` does.
pub type Pick = Rc<dyn Fn(&mut Workbench, &str, &mut Context<Workbench>)>;

/// What a harness picker lists: every harness but `excluding` (the one a pane already runs: it
/// cannot be switched to) that answers to `query`, with `chosen` marked.
#[derive(Clone, Copy, Default)]
pub(super) struct Picker<'a> {
    pub excluding: Option<&'a str>,
    pub query: &'a str,
    pub chosen: Option<&'a str>,
    /// A harness that cannot start can still be picked, to read why (the switch popover does:
    /// it disables its button instead). Otherwise it is dimmed and does nothing.
    pub pick_unavailable: bool,
}

impl Workbench {
    /// The rows of the open harness picker, or the sentence that says why there are none.
    pub(super) fn harness_rows(
        &self,
        picker: Picker,
        palette: &'static Palette,
        pick: &Pick,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let all = self.state.harnesses();
        let layout = harness_picker::layout(all, picker.query, picker.excluding);
        if layout.sections.is_empty() && layout.more.is_empty() {
            return vec![match self.state.harness_list(picker.excluding) {
                HarnessList::Failed => load_failed(palette, "retry-picker-harnesses", cx)
                    .px(px(space::X10))
                    .py(px(space::X6))
                    .into_any_element(),
                list => empty_note(&self.state, list, picker, palette),
            }];
        }
        let mut rows = Vec::new();
        for (group, items) in &layout.sections {
            rows.push(menus::heading(palette, group.title()).into_any_element());
            rows.extend(
                items
                    .iter()
                    .map(|harness| harness_row(harness, picker, palette, pick, cx)),
            );
        }
        if !layout.more.is_empty() {
            let searching = !picker.query.trim().is_empty();
            let forced = harness_picker::more_forced_expanded(&layout, searching, picker.chosen);
            let expanded = harness_picker::more_expanded(
                &layout,
                self.menus.more_harnesses(),
                searching,
                picker.chosen,
            );
            let label = format!("{MORE_TITLE} \u{b7} {}", layout.more.len());
            rows.push(if forced {
                menus::heading(palette, &label).into_any_element()
            } else {
                menus::on_pick(
                    menus::disclosure(palette, "more-harnesses", &label, expanded),
                    cx,
                    |this, cx| this.toggle_more_harnesses(cx),
                )
            });
            if expanded {
                rows.extend(
                    layout
                        .more
                        .iter()
                        .map(|harness| harness_row(harness, picker, palette, pick, cx)),
                );
            }
        }
        if picker.excluding.is_none()
            && all.iter().any(|harness| !harness.available)
            && let Some(issue) = environment_issue(&self.state, palette)
        {
            let issue = issue.px(px(space::X10)).py(px(space::X6));
            rows.push(issue.into_any_element());
        }
        rows
    }
}

/// What stands in place of harnesses the engine has not listed: that they load, or that they
/// could not be read, with the retry. None once it listed them, when an empty list means none.
pub(super) fn not_listed(
    list: HarnessList,
    palette: &'static Palette,
    key: &'static str,
    cx: &mut Context<Workbench>,
) -> Option<Div> {
    match list {
        HarnessList::Loading => Some(menus::note(palette, client_policy::HARNESSES_LOADING)),
        HarnessList::Failed => Some(load_failed(palette, key, cx)),
        HarnessList::Arrived => None,
    }
}

/// What kept the engine from reading the machine's environment, so that agents may seem missing.
pub(super) fn environment_issue(state: &soyeht_client::State, palette: &Palette) -> Option<Div> {
    let text = harness_picker::environment_issue_text(state.harness_environment_issue()?);
    Some(warning_row(palette).child(div().flex_1().min_w_0().child(text)))
}

/// The list could not be read: the words and the retry of the Mac.
pub(super) fn load_failed(
    palette: &'static Palette,
    key: &'static str,
    cx: &mut Context<Workbench>,
) -> Div {
    warning_row(palette)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(client_policy::HARNESSES_LOAD_FAILED),
        )
        .child(
            role_button(palette, key.into(), Role::Secondary)
                .child(client_policy::RETRY)
                .debug_selector(|| "harness-load-retry".to_owned())
                .own_press()
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.retry_harnesses(cx))),
        )
}

/// Why a picker shows no harness: they have not arrived, there are none, the search matches
/// nothing, or the only match is the harness the pane already runs.
fn empty_note(
    state: &soyeht_client::State,
    list: HarnessList,
    picker: Picker,
    palette: &'static Palette,
) -> AnyElement {
    let text = if list == HarnessList::Loading {
        client_policy::HARNESSES_LOADING.to_owned()
    } else if state
        .harnesses()
        .iter()
        .all(|harness| Some(harness.id.as_str()) == picker.excluding)
    {
        harness_picker::none_available()
    } else if let Some(running) = state
        .harnesses()
        .iter()
        .find(|harness| Some(harness.id.as_str()) == picker.excluding)
        .filter(|harness| harness_picker::matches(harness, picker.query))
    {
        format!(
            "{} is already active. Choose another agent to restart this conversation.",
            running.name
        )
    } else {
        format!("No agents match \u{201c}{}\u{201d}.", picker.query.trim())
    };
    menus::note(palette, text).into_any_element()
}

fn harness_row(
    harness: &HarnessInfo,
    picker: Picker,
    palette: &'static Palette,
    pick: &Pick,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let row = menus::detail_item(
        palette,
        &harness.id,
        readiness_mark(harness_picker::group_of(harness), palette),
        harness.name.clone(),
        harness_picker::status_label(harness),
        (
            picker.chosen == Some(harness.id.as_str()),
            harness.available || picker.pick_unavailable,
        ),
    );
    if !harness.available && !picker.pick_unavailable {
        return row.into_any_element();
    }
    let (id, pick) = (harness.id.clone(), Rc::clone(pick));
    menus::on_pick(row, cx, move |this, cx| pick(this, &id, cx))
}

/// The mark before a harness row, in the Mac's colors: a check while it is ready, an alert while
/// it needs the person, and a muted circle or dash while it is unchecked or not installed.
fn readiness_mark(group: Group, palette: &Palette) -> AnyElement {
    let (glyph, color) = match group {
        Group::Ready => (Icon::Check, palette.success()),
        Group::NotChecked => (Icon::Circle, palette.secondary),
        Group::SignIn | Group::CheckSetup => (Icon::Alert, palette.warning()),
        Group::NotInstalled => (Icon::Minimize, palette.secondary),
    };
    icon(glyph, desktop::INLINE_GLYPH, color).into_any_element()
}
