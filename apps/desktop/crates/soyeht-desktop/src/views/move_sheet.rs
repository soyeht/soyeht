//! "Move this session": the sheet of "Move to..." (contract 26, section 10.2), drawn from the
//! client's `Sheet` and nothing else. A flat floating card of the design C: one ink primary, a
//! check on the chosen row, no fills. The first page chooses the computer and the project and says
//! what goes and what stays; the next ones are the progress and how the move ended.

use super::{
    menus,
    prelude::*,
    sheet,
    ui::{UiSemibold, caption},
};
use crate::{
    move_ui::{self, Act},
    theme::{Palette, control, desktop, menu, pane_interior, space, type_scale},
};
use soyeht_client::r#move::{
    Action, Candidate, Ended, Names, Project, Readiness, Sheet, Stage, fill, stays_behind, warning,
    what_goes,
};
use soyeht_protocol::client_policy::{
    MOVE_BUTTON, MOVE_CANCEL_MOVE, MOVE_CHECK_FAILED, MOVE_CHECKING, MOVE_CLONE_IT, MOVE_CLOSE,
    MOVE_CONTINUE, MOVE_CONTINUE_AFTER, MOVE_DATA_NOTICE, MOVE_DIFFERENT_ORIGIN, MOVE_DONE,
    MOVE_FINISH, MOVE_FORCE, MOVE_PUSH_IT, MOVE_PUSHING, MOVE_READY, MOVE_RELEASE_KEEP,
    MOVE_SAME_PROJECT, MOVE_SHEET_MACHINE, MOVE_SHEET_PROJECT, MOVE_STOP_TURN, MOVE_TITLE,
    MOVE_TRY_AGAIN, MOVE_WAIT,
};

/// The sheet over the whole window while the person has it open.
pub(super) fn move_sheet(
    wb: &Workbench,
    cx: &mut Context<Workbench>,
    palette: &'static Palette,
) -> Option<AnyElement> {
    let ui = wb.moving.as_ref().filter(|ui| ui.shown)?;
    let card = &ui.sheet;
    let close = close_button("move-close", palette).on_click(pressed(Act::Close, cx));
    let subtitle = match &card.stage {
        // The branch is pushed from the pane's computer: its pane is what the page names.
        Stage::Choosing | Stage::Pushing => SharedString::from(ui.pane_name.clone()),
        _ => alone(card.candidate().map_or("", |chosen| &chosen.name)),
    };
    let question = move_ui::release_question(wb);
    let body = match &card.stage {
        _ if question.is_some() => release_page(question.unwrap_or_default(), palette, cx),
        Stage::Choosing => choosing_page(cx, palette, card),
        Stage::Pushing => pushing_page(palette),
        Stage::Moving { .. } => moving_page(card, cx, palette),
        Stage::Ended(ended) => {
            let paused = ui.paused_lines(&wb.state, &wb.computers);
            ended_page(ended, card, paused, palette, cx)
        }
    };
    Some(sheet::over_window(
        wb,
        "move-sheet-overlay",
        |palette, extent| {
            sheet::panel(palette, "move-sheet", extent)
                .child(sheet::header(palette, MOVE_TITLE, subtitle, close))
                .children(body)
        },
    ))
}

/// The first page: where to, what goes, and "Move".
fn choosing_page(
    cx: &mut Context<Workbench>,
    palette: &'static Palette,
    card: &Sheet,
) -> Vec<AnyElement> {
    let mut page: Vec<AnyElement> = Vec::new();
    page.push(label(palette, MOVE_SHEET_MACHINE).into_any_element());
    let computers = column()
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
        if !projects.is_empty() || card.can_clone() {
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
                    .children(card.can_clone().then(|| {
                        pick_row(
                            palette,
                            ("move-clone-it", MOVE_CLONE_IT),
                            (card.clone_it, false),
                            Act::CloneIt,
                            cx,
                        )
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
        page.push(facts(checked, palette, card.trust_notice()).into_any_element());
        page.extend(choices(palette, card, cx));
    }
    page.push(choosing_footer(card, palette, cx));
    page
}

fn choosing_footer(
    card: &Sheet,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let can_move = card.can_move();
    let notice = card.candidate().map_or_else(String::new, |chosen| {
        fill(MOVE_DATA_NOTICE, &[("machine", &chosen.name)])
    });
    let push = card.can_push().then(|| push_button(palette, false, cx));
    let go = sheet::button(palette, "move-go".into(), true)
        .when(!can_move, |button| {
            button
                .opacity(pane_interior::DISABLED_OPACITY)
                .tab_stop(false)
        })
        .on_click(pressed(Act::Start, cx))
        .child(MOVE_BUTTON);
    footer(
        palette,
        notice,
        push.into_iter()
            .chain([cancel_button(palette, cx), go.into_any_element()])
            .collect(),
    )
}

/// "Push the branch": the person's own step, which the sheet shows while it runs.
fn push_button(
    palette: &'static Palette,
    primary: bool,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    button(
        palette,
        ("move-push".into(), MOVE_PUSH_IT),
        primary,
        Act::Push,
        cx,
    )
}

/// The line of a page that waits: what is being done.
fn progress_line(text: impl Into<SharedString>) -> AnyElement {
    div()
        .ui_semibold(type_scale::BODY)
        .min_h(px(control::HEIGHT))
        .child(text.into())
        .into_any_element()
}

/// The page while the branch is pushed: one line, for the step has nothing to cancel on the
/// engine and ends when git does.
fn pushing_page(palette: &'static Palette) -> Vec<AnyElement> {
    vec![
        progress_line(MOVE_PUSHING),
        footer(palette, String::new(), Vec::new()),
    ]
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
    menus::tall_row_frame(palette, &key, (chosen, enabled))
}

/// The lines of a row of a choice, one under the other.
fn texts() -> Div {
    column().flex_1().min_w_0().gap(px(space::X2))
}

fn check_mark(palette: &Palette, shown: bool) -> Div {
    menus::check_slot(palette, shown).mt(px(space::X2))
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
    let again = matches!(
        candidate.readiness,
        Readiness::Failed | Readiness::Refused(_)
    );
    choice_frame(
        palette,
        format!("move-computer-{index}").into(),
        chosen,
        ready,
    )
    .child(
        texts()
            .child(div().child(alone(&candidate.name)))
            .children(state),
    )
    .children(again.then(|| {
        sheet::button(palette, format!("move-check-again-{index}").into(), false)
            .on_click(pressed(Act::CheckAgain, cx))
            .child(MOVE_TRY_AGAIN)
    }))
    .child(check_mark(palette, chosen))
    .when(ready, |row| {
        row.own_press().on_click(pressed(Act::Computer(index), cx))
    })
    .into_any_element()
}

/// A computer's name on a line of its own, where the words for one with no name take a capital.
fn alone(name: &str) -> SharedString {
    fill("{machine}", &[("machine", name)]).into()
}

/// A line that says why a computer cannot take the session, or what to look at: the caption's
/// size and the ink of the text, which reads on every palette (the warning colour of the terminal
/// does not read on gold).
fn said(palette: &Palette, text: &str) -> Div {
    caption(palette)
        .text_color(rgb(palette.ink))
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
        texts()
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
    .on_click(pressed(Act::Project(index), cx))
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
        pick_row(
            palette,
            ("move-same-project", MOVE_SAME_PROJECT),
            (card.confirm_same_repository, true),
            Act::SameRepository,
            cx,
        ),
    ]
}

/// What goes, and what stays: the branch, the files and how the conversation continues.
fn facts(
    checked: &soyeht_client::r#move::Checked,
    palette: &Palette,
    trust: Option<String>,
) -> Div {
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
    lines.children(trust.map(|line| caption(palette).child(SharedString::from(line))))
}

/// The switches: stopping a running turn, and what the agent does after the move.
fn choices(
    palette: &'static Palette,
    card: &Sheet,
    cx: &mut Context<Workbench>,
) -> Vec<AnyElement> {
    let mut rows = Vec::new();
    if card.turn_running() {
        rows.push(pick_row(
            palette,
            ("move-stop-turn", MOVE_STOP_TURN),
            (card.stop_turn, true),
            Act::StopTurn,
            cx,
        ));
    }
    rows.push(label(palette, MOVE_CONTINUE_AFTER).into_any_element());
    rows.push(
        column()
            .gap(px(space::X2))
            .child(pick_row(
                palette,
                ("move-continue", MOVE_CONTINUE),
                (card.continue_work, false),
                Act::Continue(true),
                cx,
            ))
            .child(pick_row(
                palette,
                ("move-wait", MOVE_WAIT),
                (!card.continue_work, false),
                Act::Continue(false),
                cx,
            ))
            .into_any_element(),
    );
    rows
}

/// A choice of the sheet: its words and, on the right, a check in a box when it is one of several
/// that are on or off (`boxed`), or the bare check of the chosen one when the choices exclude each
/// other.
fn pick_row(
    palette: &'static Palette,
    (key, text): (&'static str, &'static str),
    (on, boxed): (bool, bool),
    act: Act,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let mark = if boxed {
        div()
            .flex_none()
            .size(px(menu::CHECK_SIZE))
            .rounded(px(desktop::CHECK_BOX_RADIUS))
            .border_1()
            .border_color(rgb(palette.well))
            .children(on.then(|| icon(Icon::Check, desktop::CHECK_BOX_GLYPH, palette.accent)))
    } else {
        menus::check_slot(palette, on)
    };
    choice_frame(palette, key.into(), on, true)
        .items_center()
        .child(div().flex_1().min_w_0().child(text))
        .child(mark)
        .own_press()
        .on_click(pressed(act, cx))
        .into_any_element()
}

/// The page while the move runs: the phase and the bytes, and an engine that does not answer.
fn moving_page(
    card: &Sheet,
    cx: &mut Context<Workbench>,
    palette: &'static Palette,
) -> Vec<AnyElement> {
    let line = card.progress().unwrap_or_default();
    let mut page: Vec<AnyElement> = vec![progress_line(line)];
    page.extend(
        card.silent()
            .into_iter()
            .chain(card.waiting())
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
    paused: Vec<String>,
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
                            ..Names::default()
                        },
                    )
                }))
                .filter(|line| !line.is_empty())
                .collect::<Vec<_>>(),
            vec![done_button(palette, true, cx, false)],
        ),
        Ended::Refused {
            lines,
            turn_running,
            too_large,
        } => (
            lines.clone(),
            // Close, then the way on: stopping the turn when that is what refused, else trying
            // again (the same order as a move that stopped).
            vec![
                done_button(palette, false, cx, false),
                if *too_large && !card.pushed {
                    push_button(palette, true, cx)
                } else if *turn_running {
                    button(
                        palette,
                        ("move-stop-and-move".into(), MOVE_STOP_TURN),
                        true,
                        Act::StopAndMove,
                        cx,
                    )
                } else {
                    done_button(palette, true, cx, true)
                },
            ],
        ),
        Ended::Stopped { lines, try_again } => (
            lines.clone(),
            if *try_again {
                vec![
                    done_button(palette, false, cx, false),
                    done_button(palette, true, cx, true),
                ]
            } else {
                vec![done_button(palette, true, cx, false)]
            },
        ),
        Ended::Paused { actions, .. } => (
            paused,
            actions
                .iter()
                .enumerate()
                .map(|(order, action)| action_button(palette, *action, order == 0, cx))
                .collect(),
        ),
    };
    let mut page = said_lines(palette, &lines);
    page.push(footer(palette, String::new(), buttons));
    page
}

/// The question before a release: the answer that leaves the session as it is comes first and is the
/// one Return gives.
fn release_page(
    question: String,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> Vec<AnyElement> {
    let keep = ("move-keep".into(), MOVE_RELEASE_KEEP);
    let buttons = vec![
        button(palette, keep, true, Act::Close, cx),
        action_button(palette, Action::Force, false, cx),
    ];
    let mut page = said_lines(palette, &[question]);
    page.push(footer(palette, String::new(), buttons));
    page
}

/// The lines of a last page: what happened, and under it what follows from it.
fn said_lines(palette: &'static Palette, lines: &[String]) -> Vec<AnyElement> {
    lines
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
        .collect()
}

/// A button of the sheet: its words, and what pressing it does.
fn button(
    palette: &'static Palette,
    (key, text): (String, &'static str),
    primary: bool,
    act: Act,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    sheet::button(palette, key.into(), primary)
        .on_click(pressed(act, cx))
        .child(text)
        .into_any_element()
}

/// "Close" the sheet, or "Try again", which takes the person back to the first page.
fn done_button(
    palette: &'static Palette,
    primary: bool,
    cx: &mut Context<Workbench>,
    again: bool,
) -> AnyElement {
    let (key, text, act) = if again {
        ("move-again", MOVE_TRY_AGAIN, Act::Back)
    } else {
        ("move-done", MOVE_CLOSE, Act::Close)
    };
    button(palette, (key.into(), text), primary, act, cx)
}

fn cancel_button(palette: &'static Palette, cx: &mut Context<Workbench>) -> AnyElement {
    sheet::button(palette, "move-cancel".into(), false)
        .debug_selector(|| "move-cancel".to_owned())
        .on_click(pressed(Act::Cancel, cx))
        .child("Cancel")
        .into_any_element()
}

/// One of the three answers about a move that stopped half way.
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
    button(
        palette,
        (format!("move-{action:?}"), text),
        primary,
        Act::Decide(action),
        cx,
    )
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

/// A press that does what `act` says to the sheet.
fn pressed(
    act: Act,
    cx: &mut Context<Workbench>,
) -> impl Fn(&ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static {
    cx.listener(move |this, _: &ClickEvent, _, cx| move_ui::act(this, act, cx))
}
