//! "Move this session": the sheet of "Move to..." (contract 26, section 10.2), drawn from the
//! client's `Sheet` and nothing else. A flat floating card of the design C: one ink primary, a
//! check on the chosen row, no fills. The first page chooses the computer and the project and says
//! what goes and what stays; the next ones are the progress and how the move ended.

use super::{
    prelude::*,
    sheet,
    ui::{Typeface, UiSemibold, caption},
};
use crate::{
    move_ui::Toggle,
    theme::{Palette, control, menu, pane_interior, space, type_scale},
};
use soyeht_client::r#move::{
    Action, Candidate, Ended, Names, Project, Readiness, Sheet, Stage, fill, stays_behind, warning,
    what_goes,
};
use soyeht_protocol::client_policy::{
    MOVE_BUTTON, MOVE_CANCEL_MOVE, MOVE_CHECK_FAILED, MOVE_CHECKING, MOVE_CONTINUE,
    MOVE_CONTINUE_AFTER, MOVE_DATA_NOTICE, MOVE_DIFFERENT_ORIGIN, MOVE_DONE, MOVE_FINISH,
    MOVE_FORCE, MOVE_READY, MOVE_SAME_PROJECT, MOVE_SHEET_MACHINE, MOVE_SHEET_PROJECT,
    MOVE_STOP_TURN, MOVE_TITLE, MOVE_TRY_AGAIN, MOVE_WAIT,
};

impl Workbench {
    /// The sheet over the whole window while the person has it open.
    pub(super) fn move_sheet(
        &self,
        cx: &mut Context<Self>,
        palette: &'static Palette,
    ) -> Option<AnyElement> {
        let ui = self.moving.as_ref().filter(|ui| ui.shown)?;
        let (width, height) =
            super::trust_prompt::sheet_extent((self.window.width, self.window.height));
        let card = &ui.sheet;
        let close = close_button("move-close", palette)
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.close_move_sheet(cx)));
        let subtitle = match &card.stage {
            Stage::Choosing => SharedString::from(ui.pane_name.clone()),
            _ => SharedString::from(card.candidate().map(|c| c.name.clone()).unwrap_or_default()),
        };
        let body = match &card.stage {
            Stage::Choosing => self.choosing_page(card, palette, cx),
            Stage::Moving { .. } => moving_page(card, palette, cx),
            Stage::Ended(ended) => ended_page(ended, card, palette, cx),
        };
        let panel = sheet::panel(palette, "move-sheet", (width, height))
            .child(sheet::header(palette, MOVE_TITLE, subtitle, close))
            .children(body);
        Some(
            sheet::centered_layer(palette)
                .id("move-sheet-overlay")
                .occlude()
                .child(panel)
                .into_any_element(),
        )
    }

    /// The first page: where to, what goes, and "Move".
    fn choosing_page(
        &self,
        card: &Sheet,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut page: Vec<AnyElement> = Vec::new();
        page.push(label(palette, MOVE_SHEET_MACHINE).into_any_element());
        let computers =
            column()
                .gap(px(space::X2))
                .children(
                    card.candidates
                        .iter()
                        .enumerate()
                        .map(|(index, candidate)| {
                            computer_row(palette, index, candidate, card.chosen == Some(index), cx)
                        }),
                );
        page.push(computers.into_any_element());
        if let Some(chosen) = card.candidate() {
            let projects = card.projects();
            if !projects.is_empty() {
                page.push(
                    label(
                        palette,
                        &fill(MOVE_SHEET_PROJECT, &[("machine", &chosen.name)]),
                    )
                    .into_any_element(),
                );
                page.push(
                    column()
                        .gap(px(space::X2))
                        .children(projects.iter().enumerate().map(|(index, project)| {
                            project_row(palette, index, project, card.project == Some(index), cx)
                        }))
                        .into_any_element(),
                );
            }
            if card.needs_confirmation() {
                page.extend(same_project_rows(
                    card,
                    &projects,
                    &chosen.name,
                    palette,
                    cx,
                ));
            }
        }
        if let Some(checked) = card.checked() {
            page.push(facts(card, checked, palette).into_any_element());
            page.extend(choices(card, palette, cx));
        }
        page.push(self.choosing_footer(card, palette, cx));
        page
    }

    fn choosing_footer(
        &self,
        card: &Sheet,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let can_move = card.can_move();
        let notice = card.candidate().map_or_else(String::new, |chosen| {
            fill(MOVE_DATA_NOTICE, &[("machine", &chosen.name)])
        });
        let go = sheet::button(palette, "move-go".into(), true)
            .when(!can_move, |button| {
                button.opacity(pane_interior::DISABLED_OPACITY)
            })
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                if can_move {
                    this.start_move(cx);
                }
            }))
            .child(MOVE_BUTTON);
        footer(
            palette,
            notice,
            vec![cancel_button(palette, cx), go.into_any_element()],
        )
    }
}

/// The small heading of a block of the first page.
fn label(palette: &Palette, text: &str) -> Div {
    div()
        .ui_semibold(type_scale::SMALL)
        .text_color(rgb(palette.secondary))
        .child(SharedString::from(text.to_owned()))
}

/// What a row of a choice looks like: its text on the left and the check of the chosen one on the
/// right, the room for it kept on every row so that the texts line up.
fn choice_frame(
    palette: &Palette,
    key: SharedString,
    chosen: bool,
    enabled: bool,
) -> gpui::Stateful<Div> {
    row()
        .id(key)
        .items_start()
        .gap(px(space::X10))
        .px(px(space::X10))
        .py(px(space::X6))
        .min_h(px(menu::ROW_HEIGHT))
        .rounded(px(menu::ROW_RADIUS))
        .ui()
        .text_size(px(type_scale::CAPTION))
        .chosen_weight(chosen)
        .text_color(rgb(palette.ink))
        .when(enabled, |row| {
            row.cursor_pointer()
                .hover(|style| style.bg(rgb(palette.hover)))
        })
        .when(!enabled, |row| row.cursor_default())
}

fn check_mark(palette: &Palette, shown: bool) -> Div {
    let slot = div()
        .flex_none()
        .size(px(menu::CHECK_SIZE))
        .mt(px(space::X2));
    if shown {
        slot.child(icon(Icon::Check, menu::CHECK_SIZE, palette.accent))
    } else {
        slot
    }
}

/// A computer of the list: its name, what it said, and the check when it is the chosen one.
fn computer_row(
    palette: &'static Palette,
    index: usize,
    candidate: &Candidate,
    chosen: bool,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let ready = matches!(candidate.readiness, Readiness::Ready(_));
    let state = match &candidate.readiness {
        Readiness::Checking => vec![caption(palette).child(MOVE_CHECKING).into_any_element()],
        Readiness::Ready(_) => vec![caption(palette).child(MOVE_READY).into_any_element()],
        Readiness::Refused(lines) => lines
            .iter()
            .map(|line| said(palette, line).into_any_element())
            .collect(),
        Readiness::Failed => vec![
            said(
                palette,
                &fill(MOVE_CHECK_FAILED, &[("machine", &candidate.name)]),
            )
            .into_any_element(),
        ],
    };
    let again = candidate.readiness == Readiness::Failed;
    choice_frame(
        palette,
        format!("move-computer-{index}").into(),
        chosen,
        ready,
    )
    .child(
        column()
            .flex_1()
            .min_w_0()
            .gap(px(space::X2))
            .child(div().child(SharedString::from(candidate.name.clone())))
            .children(state),
    )
    .children(again.then(|| {
        sheet::button(palette, format!("move-check-again-{index}").into(), false)
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.check_move_again(cx)))
            .child(MOVE_TRY_AGAIN)
    }))
    .child(check_mark(palette, chosen))
    .when(ready, |row| {
        row.own_press().on_click(
            cx.listener(move |this, _: &ClickEvent, _, cx| this.choose_move_computer(index, cx)),
        )
    })
    .into_any_element()
}

/// A line that says why a computer cannot take the session, in the warning ink.
fn said(palette: &Palette, text: &str) -> Div {
    div()
        .font_weight(FontWeight::NORMAL)
        .text_size(px(type_scale::CONTROL))
        .text_color(rgb(palette.warning()))
        .child(SharedString::from(text.to_owned()))
}

/// A project of the chosen computer: its name, its folder as that computer says it, and the check.
fn project_row(
    palette: &'static Palette,
    index: usize,
    project: &Project,
    chosen: bool,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    choice_frame(
        palette,
        format!("move-project-{index}").into(),
        chosen,
        true,
    )
    .child(
        column()
            .flex_1()
            .min_w_0()
            .gap(px(space::X2))
            .child(
                div()
                    .truncate()
                    .child(SharedString::from(project.workspace.name.clone())),
            )
            .child(
                caption(palette)
                    .truncate()
                    .child(SharedString::from(project.workspace.folder.clone())),
            ),
    )
    .child(check_mark(palette, chosen))
    .own_press()
    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.choose_move_project(index, cx)))
    .into_any_element()
}

/// The chosen project has another origin: what the computer said, and the switch that says it is
/// the same project.
fn same_project_rows(
    card: &Sheet,
    projects: &[Project],
    machine: &str,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> Vec<AnyElement> {
    let origin = card
        .project
        .and_then(|index| projects.get(index))
        .and_then(|project| project.workspace.origin.clone())
        .unwrap_or_default();
    vec![
        said(
            palette,
            &fill(
                MOVE_DIFFERENT_ORIGIN,
                &[("machine", machine), ("origin", &origin)],
            ),
        )
        .into_any_element(),
        switch_row(
            palette,
            "move-same-project",
            MOVE_SAME_PROJECT,
            card.confirm_same_repository,
            Toggle::SameRepository,
            cx,
        ),
    ]
}

/// What goes, and what stays: the branch, the files and how the conversation continues.
fn facts(card: &Sheet, checked: &soyeht_client::r#move::Checked, palette: &Palette) -> Div {
    let _ = card;
    let mut lines = column().gap(px(space::X4));
    lines = lines.child(
        row()
            .gap(px(space::X6))
            .child(icon(Icon::Branch, menu::ICON_SIZE, palette.secondary))
            .child(
                div()
                    .ui_semibold(type_scale::CAPTION)
                    .truncate()
                    .child(SharedString::from(checked.summary.branch.clone())),
            ),
    );
    for line in what_goes(&checked.summary) {
        lines = lines.child(caption(palette).child(SharedString::from(line)));
    }
    for line in stays_behind(&checked.summary) {
        lines = lines.child(caption(palette).child(SharedString::from(line)));
    }
    for line in checked
        .warnings
        .iter()
        .map(|found| warning(found, Default::default()))
        .filter(|line| !line.is_empty())
    {
        lines = lines.child(said(palette, &line));
    }
    lines
}

/// The switches: stopping a running turn, and what the agent does after the move.
fn choices(
    card: &Sheet,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> Vec<AnyElement> {
    let mut rows = Vec::new();
    if card.turn_running() {
        rows.push(switch_row(
            palette,
            "move-stop-turn",
            MOVE_STOP_TURN,
            card.stop_turn,
            Toggle::StopTurn,
            cx,
        ));
    }
    rows.push(label(palette, MOVE_CONTINUE_AFTER).into_any_element());
    rows.push(
        column()
            .gap(px(space::X2))
            .child(after_row(
                palette,
                "move-continue",
                MOVE_CONTINUE,
                card.continue_work,
                true,
                cx,
            ))
            .child(after_row(
                palette,
                "move-wait",
                MOVE_WAIT,
                !card.continue_work,
                false,
                cx,
            ))
            .into_any_element(),
    );
    rows
}

/// A choice that is on or off: its words and a check in a box.
fn switch_row(
    palette: &'static Palette,
    key: &'static str,
    text: &'static str,
    on: bool,
    toggle: Toggle,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    choice_frame(palette, key.into(), on, true)
        .items_center()
        .child(div().flex_1().min_w_0().child(text))
        .child(
            div()
                .flex_none()
                .size(px(menu::CHECK_SIZE))
                .rounded(px(space::X4))
                .border_1()
                .border_color(rgb(palette.well))
                .children(on.then(|| icon(Icon::Check, menu::CHECK_SIZE - 2.0, palette.accent))),
        )
        .own_press()
        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.toggle_move(toggle, cx)))
        .into_any_element()
}

/// One of the two answers to "After the move"; the chosen one has the check.
fn after_row(
    palette: &'static Palette,
    key: &'static str,
    text: &'static str,
    chosen: bool,
    continue_work: bool,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    choice_frame(palette, key.into(), chosen, true)
        .items_center()
        .child(div().flex_1().min_w_0().child(text))
        .child(check_mark(palette, chosen).mt_0())
        .own_press()
        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
            this.toggle_move(Toggle::Continue(continue_work), cx);
        }))
        .into_any_element()
}

/// The page while the move runs: the phase and the bytes, and an engine that does not answer.
fn moving_page(
    card: &Sheet,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> Vec<AnyElement> {
    let line = card.progress().unwrap_or_default();
    let mut page: Vec<AnyElement> = vec![
        div()
            .ui_semibold(type_scale::BODY)
            .min_h(px(control::HEIGHT))
            .child(SharedString::from(line))
            .into_any_element(),
    ];
    page.extend(
        card.silent()
            .map(|text| said(palette, &text).into_any_element()),
    );
    page.push(footer(
        palette,
        String::new(),
        vec![cancel_button(palette, cx)],
    ));
    page
}

/// The last page: what the move ended in, and what the person can do about it.
fn ended_page(
    ended: &Ended,
    card: &Sheet,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> Vec<AnyElement> {
    let machine = card.candidate().map_or("", |chosen| chosen.name.as_str());
    let (lines, buttons) = match ended {
        Ended::Moved(arrival) => (
            std::iter::once(fill(MOVE_DONE, &[("machine", machine)]))
                .chain(arrival.warnings.iter().map(|found| {
                    warning(
                        found,
                        Names {
                            machine,
                            harness: "",
                        },
                    )
                }))
                .filter(|line| !line.is_empty())
                .collect::<Vec<_>>(),
            vec![close_button_labelled(palette, true, cx)],
        ),
        Ended::Refused(lines) => (
            lines.clone(),
            vec![
                again_button(palette, false, cx),
                close_button_labelled(palette, true, cx),
            ],
        ),
        Ended::Stopped { lines, try_again } => (
            lines.clone(),
            if *try_again {
                vec![
                    close_button_labelled(palette, false, cx),
                    again_button(palette, true, cx),
                ]
            } else {
                vec![close_button_labelled(palette, true, cx)]
            },
        ),
        Ended::Paused { lines, actions, .. } => (
            lines.clone(),
            actions
                .iter()
                .enumerate()
                .map(|(order, action)| action_button(palette, *action, order == 0, cx))
                .collect(),
        ),
    };
    let mut page: Vec<AnyElement> = lines
        .iter()
        .enumerate()
        .map(|(order, line)| {
            let text = if order == 0 {
                div().ui_semibold(type_scale::LABEL)
            } else {
                caption(palette)
            };
            text.child(SharedString::from(line.clone()))
                .into_any_element()
        })
        .collect();
    page.push(footer(palette, String::new(), buttons));
    page
}

fn action_button(
    palette: &'static Palette,
    action: Action,
    primary: bool,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let text = match action {
        Action::Finish => MOVE_FINISH,
        Action::CancelMove => MOVE_CANCEL_MOVE,
        Action::Force => MOVE_FORCE,
    };
    sheet::button(palette, format!("move-{action:?}").into(), primary)
        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.decide_move(action, cx)))
        .child(text)
        .into_any_element()
}

fn again_button(
    palette: &'static Palette,
    primary: bool,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    sheet::button(palette, "move-again".into(), primary)
        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.back_to_choosing(cx)))
        .child(MOVE_TRY_AGAIN)
        .into_any_element()
}

fn close_button_labelled(
    palette: &'static Palette,
    primary: bool,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    sheet::button(palette, "move-done".into(), primary)
        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.close_move_sheet(cx)))
        .child("Close")
        .into_any_element()
}

fn cancel_button(palette: &'static Palette, cx: &mut Context<Workbench>) -> AnyElement {
    sheet::button(palette, "move-cancel".into(), false)
        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.cancel_move(cx)))
        .child("Cancel")
        .into_any_element()
}

/// The foot of the sheet: a sentence on the left, and the buttons on the right.
fn footer(palette: &Palette, notice: String, buttons: Vec<AnyElement>) -> AnyElement {
    row()
        .gap(px(space::X12))
        .items_end()
        .child(
            caption(palette)
                .flex_1()
                .min_w_0()
                .child(SharedString::from(notice)),
        )
        .child(row().flex_none().gap(px(space::X8)).children(buttons))
        .into_any_element()
}
