//! The detail of a task: a panel at the side of the surface with what the engine knows of it.

use super::chips::{capsule, owner_chip, priority_chip, role_color, state_chip, tab_stop};
use crate::{
    neo::{self, Float},
    theme::{Palette, desktop, layout, menu, pane_interior, radius, space, type_scale},
    views::{
        controls::flat_block, form_fields::single_line, menus, prelude::*, sheet, ui::pressable,
    },
};
use soyeht_client::{Connection, tasks};
use soyeht_protocol::{Attempt, Subitem, SubitemState, Task};

/// A section of the detail: a small heading over its content.
fn group(palette: &Palette, heading: impl Into<SharedString>, content: Div) -> Div {
    column()
        .gap(px(space::X8))
        .child(
            chrome_text(FontWeight::BOLD, type_scale::MICRO)
                .text_color(rgb(palette.secondary))
                .child(SharedString::from(heading.into().to_uppercase())),
        )
        .child(content)
}

fn text_block(text: impl Into<SharedString>, color: u32) -> Div {
    div()
        .text_size(px(type_scale::CONTROL))
        .text_color(rgb(color))
        .child(text.into())
}

/// A list of declarations in a well, or "None declared."
fn declarations(palette: &Palette, title: &str, values: Vec<String>) -> Div {
    flat_block(palette)
        .py(px(space::X12))
        .gap(px(space::X5))
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(type_scale::SMALL))
                .child(SharedString::from(title.to_owned())),
        )
        .children(if values.is_empty() {
            vec![text_block("None declared.", palette.secondary).text_size(px(type_scale::SMALL))]
        } else {
            values
                .into_iter()
                .map(|value| {
                    div()
                        .mono()
                        .text_size(px(type_scale::SMALL))
                        .child(SharedString::from(value))
                })
                .collect()
        })
}

impl Workbench {
    /// The panel of the open task, or none when no task is open.
    pub(super) fn task_sheet(
        &mut self,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (workspace_id, task_id) = self.tasks_ui.selected.clone()?;
        let task = self.state.task(&workspace_id, &task_id).cloned();
        let body = match &task {
            Some(task) => self.task_content(task, palette, cx),
            None => text_block("This task is no longer in the list.", palette.secondary),
        };
        let comment_bar = task
            .is_some()
            .then(|| self.comment_bar(palette, cx))
            .flatten();
        Some(
            neo::floating(palette, Float::Sheet, radius::PANEL)
                .id(id("task-sheet", &task_id))
                .absolute()
                .top(px(space::X8))
                .right(px(space::X12))
                .bottom(px(space::X12))
                .w(px(layout::TASK_SHEET_WIDTH))
                .max_h(px(layout::TASK_SHEET_HEIGHT))
                .flex()
                .flex_col()
                .gap(px(space::X12))
                .px(px(space::X18))
                .py(px(space::X18))
                .occlude()
                .child(
                    row()
                        .gap(px(space::X8))
                        .child(
                            div()
                                .mono_bold(type_scale::CONTROL, palette.muted)
                                .child(SharedString::from(task_id.clone())),
                        )
                        .child(spacer())
                        .child(
                            close_button(id("task-sheet-close", &task_id), palette).on_click(
                                cx.listener(|this, _: &ClickEvent, _, cx| this.close_task(cx)),
                            ),
                        ),
                )
                .child(
                    div()
                        .id(id("task-sheet-scroll", &task_id))
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .child(body),
                )
                .children(comment_bar)
                .into_any_element(),
        )
    }

    /// Whether the engine can take what the detail offers.
    fn connected(&self) -> bool {
        self.state.connection == Connection::Connected
    }

    fn task_content(&self, task: &Task, palette: &'static Palette, cx: &mut Context<Self>) -> Div {
        let detail = self.state.task_detail(&task.workspace_id, &task.task_id);
        let comments = detail.map_or_else(Vec::new, |detail| detail.comments.clone());
        let subitems = detail.map_or_else(Vec::new, |detail| detail.subitems.clone());
        let attempts = detail.map_or_else(Vec::new, |detail| detail.attempts.clone());
        let timeline = detail.map(tasks::timeline).unwrap_or_default();
        let head = self.task_head(task, palette, cx);
        let drift = self.drift(task, &comments, palette);
        column()
            .gap(px(space::X12))
            .child(head)
            .child(group(
                palette,
                "Description",
                text_block(task.description.clone(), palette.ink),
            ))
            .child(group(
                palette,
                "Must not change",
                flat_block(palette)
                    .py(px(space::X12))
                    .child(text_block(task.must_not_change.clone(), palette.ink)),
            ))
            .children(task.how_to_verify.as_ref().map(|how| {
                group(
                    palette,
                    "How to verify",
                    text_block(how.clone(), palette.ink),
                )
            }))
            .children(task.blocking.as_ref().map(|blocking| {
                group(
                    palette,
                    tasks::blocking_heading(blocking),
                    text_block(blocking.reason.clone(), palette.ink),
                )
            }))
            .child(subitems_group(&subitems, palette))
            .child(attempts_group(&attempts, palette))
            .child(group(
                palette,
                "Summary",
                match &task.summary {
                    Some(summary) => text_block(summary.clone(), palette.ink),
                    None => text_block("No summary yet.", palette.secondary),
                },
            ))
            .child(group(palette, "Drift review", drift))
            .child(timeline_group(timeline, palette))
    }

    /// The title, the state menu, priority, owner, review badge, dispatch button and runner.
    fn task_head(&self, task: &Task, palette: &'static Palette, cx: &mut Context<Self>) -> Div {
        let owner = self.owner_name(task);
        let state_control = self.state_control(task, palette, cx);
        let dispatch_button = (!tasks::ready_to_dispatch(&[task]).is_empty()).then(|| {
            let (workspace, task_id) = (task.workspace_id.clone(), task.task_id.clone());
            let enabled = self.connected()
                && !self
                    .tasks_ui
                    .is_dispatching(&task.workspace_id, &task.task_id);
            pressable(
                sheet::button(palette, id("task-detail-dispatch", &task.task_id), true)
                    .child(icon(Icon::Send, desktop::INLINE_GLYPH, palette.face))
                    .child("Dispatch to pane"),
                enabled,
                cx,
                move |this, cx| this.dispatch_task(&workspace, &task_id, cx),
            )
        });
        let facts = row()
            .gap(px(space::X8))
            .flex_wrap()
            .child(state_control)
            .child(priority_chip(&task.priority, palette))
            .children(owner.map(|name| owner_chip(&name, palette)))
            .children(task.review_badge.as_ref().map(|badge| {
                capsule(
                    palette.well,
                    tasks::badge_title(badge),
                    role_color(tasks::badge_role(badge), palette),
                )
            }));
        let runner = row()
            .gap(px(space::X8))
            .flex_wrap()
            .child(
                row()
                    .gap(px(space::X6))
                    .px(px(space::X10))
                    .py(px(space::X4))
                    .rounded_full()
                    .bg(rgb(palette.well))
                    .chrome_bold(type_scale::SMALL)
                    .child(icon(Icon::Cpu, desktop::INLINE_GLYPH, palette.ink))
                    .child(SharedString::from(tasks::runner_name(
                        task.executor.as_ref(),
                    ))),
            )
            .children(task.worktree.as_ref().map(|worktree| {
                div()
                    .mono()
                    .truncate()
                    .text_size(px(type_scale::SMALL))
                    .text_color(rgb(palette.muted))
                    .child(SharedString::from(format!(
                        "{} \u{b7} attempt {}",
                        worktree.branch, task.current_attempt
                    )))
            }))
            .children(dispatch_button);
        column()
            .gap(px(space::X12))
            .child(
                chrome_text(FontWeight::BOLD, type_scale::HEADING)
                    .child(SharedString::from(task.title.clone())),
            )
            .child(facts)
            .child(runner)
    }

    /// The state chip and its flat menu of valid moves, reachable by pointer and keyboard.
    fn state_control(&self, task: &Task, palette: &'static Palette, cx: &mut Context<Self>) -> Div {
        let chevron_color = if task.state == soyeht_protocol::TaskState::InProgress {
            palette.on_accent
        } else {
            role_color(tasks::state_role(&task.state), palette)
        };
        let chip = tab_stop(
            state_chip(&task.state, palette).id(id("task-state-chip", &task.task_id)),
            self.tasks_ui.form.is_none(),
            palette,
        )
        .flex()
        .flex_row()
        .items_center()
        .gap(px(space::X4))
        .cursor_pointer()
        .own_press()
        .child(icon(
            if self.tasks_ui.state_menu {
                Icon::ChevronUp
            } else {
                Icon::ChevronDown
            },
            desktop::CHEVRON_GLYPH,
            chevron_color,
        ))
        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_task_state_menu(cx)));
        let menu_panel = self.tasks_ui.state_menu.then(|| {
            neo::floating(palette, Float::Menu, radius::CONTROL)
                .id("task-state-menu")
                .absolute()
                .top_full()
                .left_0()
                .mt(px(space::X4))
                .p(px(menu::PADDING))
                .min_w(px(menu::MIN_WIDTH))
                .occlude()
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.tasks_ui.state_menu = false;
                    cx.notify();
                }))
                .child(self.state_moves(task, palette, cx))
        });
        div()
            .relative()
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" && this.tasks_ui.state_menu {
                    this.toggle_task_state_menu(cx);
                    cx.stop_propagation();
                }
            }))
            .child(chip)
            .children(menu_panel)
    }

    /// The moves a person may make from the state of the task.
    fn state_moves(&self, task: &Task, palette: &'static Palette, cx: &mut Context<Self>) -> Div {
        let choices = tasks::moves(&task.state);
        let enabled =
            self.connected() && !self.tasks_ui.is_moving(&task.workspace_id, &task.task_id);
        let items: Vec<AnyElement> = choices
            .into_iter()
            .map(|choice| {
                let (workspace, task_id) = (task.workspace_id.clone(), task.task_id.clone());
                let row = tab_stop(
                    menus::item(palette, choice.title, choice.title),
                    enabled,
                    palette,
                )
                .when(!enabled, |item| {
                    item.opacity(pane_interior::DISABLED_OPACITY)
                        .cursor_default()
                });
                if enabled {
                    menus::on_pick(row, cx, move |this, cx| {
                        this.tasks_ui.state_menu = false;
                        this.move_task(&workspace, &task_id, choice.to.clone(), cx);
                    })
                } else {
                    row.into_any_element()
                }
            })
            .collect();
        div().child(menus::list(items))
    }

    /// The one-line comment field and send button at the foot of the detail sheet.
    fn comment_bar(&self, palette: &'static Palette, cx: &mut Context<Self>) -> Option<Div> {
        let comment = self.tasks_ui.open_comment()?;
        let has_text = !comment.field.read(cx).draft().text().trim().is_empty();
        let can_send = self.connected() && comment.sending.is_none() && has_text;
        let field = comment.field.clone();
        Some(
            row()
                .gap(px(space::X8))
                .pt(px(space::X10))
                .border_t_1()
                .border_color(rgb(palette.well))
                .child(grow().child(single_line(palette, &field, cx)))
                .child(pressable(
                    sheet::button(palette, "task-comment-send".into(), true).child(icon(
                        Icon::Send,
                        desktop::INLINE_GLYPH,
                        palette.face,
                    )),
                    can_send,
                    cx,
                    |this, cx| this.submit_task_comment(cx),
                )),
        )
    }

    /// What the reviewer found: the contract changes and edits out of scope the task declares,
    /// and the lines of the comments that name a change.
    fn drift(&self, task: &Task, comments: &[soyeht_protocol::Comment], palette: &Palette) -> Div {
        let changes = task
            .contract_changes
            .iter()
            .flatten()
            .map(tasks::contract_change)
            .collect();
        let edits = task
            .out_of_scope_edits
            .iter()
            .flatten()
            .map(tasks::out_of_scope_edit)
            .collect();
        let findings = tasks::drift_findings(comments);
        column()
            .gap(px(space::X8))
            .child(declarations(palette, "Contract changes", changes))
            .child(declarations(palette, "Out-of-scope edits", edits))
            .children(if findings.is_empty() {
                vec![text_block("No reviewer findings.", palette.secondary)]
            } else {
                findings
                    .into_iter()
                    .map(|line| {
                        div()
                            .mono()
                            .text_size(px(type_scale::SMALL))
                            .child(SharedString::from(line))
                    })
                    .collect()
            })
    }
}

/// The subitems, each with a mark that says whether it is done, and who has it.
fn subitems_group(subitems: &[Subitem], palette: &Palette) -> Div {
    let lines: Vec<Div> = if subitems.is_empty() {
        vec![text_block("No subitems.", palette.secondary)]
    } else {
        subitems
            .iter()
            .map(|item| {
                let done = item.state == SubitemState::Done;
                row()
                    .gap(px(space::X8))
                    .text_size(px(type_scale::CAPTION))
                    .text_color(rgb(if done { palette.muted } else { palette.ink }))
                    .child(icon(
                        if done { Icon::Check } else { Icon::Circle },
                        desktop::INLINE_GLYPH,
                        if done {
                            palette.success()
                        } else {
                            palette.muted
                        },
                    ))
                    .child(div().flex_1().child(SharedString::from(item.text.clone())))
                    .children(item.agent.clone().map(|agent| {
                        div()
                            .text_size(px(type_scale::SMALL))
                            .text_color(rgb(palette.muted))
                            .child(SharedString::from(agent))
                    }))
            })
            .collect()
    };
    group(
        palette,
        tasks::subitems_title(subitems),
        column().gap(px(space::X8)).children(lines),
    )
}

/// The attempts to do the task: who tried, how it went and what they said.
fn attempts_group(attempts: &[Attempt], palette: &Palette) -> Div {
    group(
        palette,
        "Attempts",
        column()
            .gap(px(space::X8))
            .children(attempts.iter().map(|attempt| {
                column()
                    .gap(px(space::X3))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(type_scale::CONTROL))
                            .child(SharedString::from(tasks::attempt_line(attempt))),
                    )
                    .child(
                        text_block(tasks::attempt_outcome(attempt), palette.secondary)
                            .text_size(px(type_scale::SMALL)),
                    )
                    .children(attempt.summary.clone().map(|summary| {
                        text_block(summary, palette.ink).text_size(px(type_scale::SMALL))
                    }))
            })),
    )
}

/// The moves between states and the comments, oldest first, each with its author.
fn timeline_group(entries: Vec<tasks::TimelineEntry>, palette: &Palette) -> Div {
    group(
        palette,
        "History and comments",
        column()
            .gap(px(space::X6))
            .children(entries.into_iter().map(|entry| {
                column()
                    .gap(px(space::X2))
                    .children(
                        entry
                            .author
                            .as_deref()
                            .map(|author| owner_chip(author, palette)),
                    )
                    .child(
                        text_block(
                            entry.text.clone(),
                            if entry.author.is_none() {
                                palette.secondary
                            } else {
                                palette.ink
                            },
                        )
                        .font_weight(FontWeight::MEDIUM),
                    )
                    .child(
                        div()
                            .mono()
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(px(type_scale::MICRO))
                            .text_color(rgb(palette.muted))
                            .child(SharedString::from(entry.at)),
                    )
            })),
    )
}
