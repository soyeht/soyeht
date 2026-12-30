//! The workspace's tasks, as the Mac's task screen draws them: a pane card with a header
//! capsule, a toolbar, and the board or the list; a panel with the detail of the task opened,
//! another for a new task, and the lists the header and the Dispatch button open.

mod board;
mod chips;
mod detail;
mod list;
mod new_task;

use crate::{
    neo::{self, Float},
    popup_fit,
    tasks_ui::TaskView,
    theme::{Palette, control, desktop, layout, pane_layout, radius, space, type_scale},
    views::{
        agent::pill,
        controls::flat_block,
        prelude::*,
        ui::{bounds_probe, empty_state, hint, mono_label, select_box},
    },
};
use soyeht_client::{
    Connection,
    tasks::{self, NewTaskPlace},
};
use soyeht_protocol::Task;

/// The raised panel of the lists the header's summary and the Dispatch button open, `top` from
/// the top of the surface it floats over, which is `surface_height` tall. It is as tall as the
/// surface has room for under it, and its list scrolls.
fn popover(
    palette: &'static Palette,
    (id, width, top): (&'static str, f32, f32),
    surface_height: f32,
) -> gpui::Stateful<Div> {
    neo::floating(palette, Float::Menu, radius::CONTROL)
        .absolute()
        .top(px(top))
        .w(px(width))
        .max_h(px(popup_fit::height_from(top, surface_height)))
        .flex()
        .flex_col()
        .gap(px(space::X10))
        .p(px(space::X14))
        .id(id)
        .debug_selector(move || id.to_owned())
        .overflow_y_scroll()
        .occlude()
}

impl Workbench {
    /// The tasks surface of the selected workspace.
    pub(in crate::views) fn tasks_surface(
        &mut self,
        workspace_id: &str,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let held: Vec<Task> = self.state.tasks_in(workspace_id).cloned().collect();
        let name = self.state.workspace(workspace_id).map_or_else(
            || "Workspace".to_owned(),
            |workspace| workspace.name.clone(),
        );
        let attention = self.state.attention_in(workspace_id).len();
        let summary = tasks::summary(&held.iter().collect::<Vec<_>>(), attention);
        let connected = self.state.connection == Connection::Connected;
        let view = self.tasks_ui.view;
        let new_task = tasks::new_task_place(!held.is_empty());
        let content = if new_task == NewTaskPlace::EmptyState {
            self.tasks_empty(palette, connected, cx)
        } else if view == TaskView::Board {
            self.board(&held, palette, cx)
        } else {
            self.list(cx, &held, palette)
        };
        let header = self.tasks_header(&name, &summary, view, palette, cx);
        let toolbar = self.tasks_toolbar(view, new_task, connected, palette, cx);
        let surface_height = self
            .tasks_ui
            .card_height
            .unwrap_or(self.window.height - layout::TOP_BAR_HEIGHT);
        let popovers = [
            self.attention_popover(workspace_id, surface_height, palette, cx),
            self.dispatch_popover(&held, surface_height, palette, cx),
            self.task_sheet(palette, cx),
            self.new_task_sheet(palette, cx),
        ];
        let workbench = cx.entity();
        let probe = bounds_probe(move |bounds, cx| {
            let height = Some(f32::from(bounds.size.height));
            workbench.update(cx, |this, cx| {
                if this.tasks_ui.card_height != height {
                    this.tasks_ui.card_height = height;
                    cx.notify();
                }
            });
        });
        neo::pane_shell(palette)
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(space::X8))
            .p(px(pane_layout::PANE_CARD_INSET))
            .child(probe)
            .child(header)
            .child(
                column()
                    .flex_1()
                    .min_h_0()
                    .gap(px(space::X14))
                    .px(px(space::X16))
                    .py(px(space::X14))
                    .child(toolbar)
                    .child(content),
            )
            .children(popovers.into_iter().flatten())
            .into_any_element()
    }

    /// "tasks · Soyeht CI", what needs the person, the board and the list buttons.
    fn tasks_header(
        &mut self,
        name: &str,
        summary: &str,
        view: TaskView,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> Div {
        let button = |key: &'static str,
                      glyph: Icon,
                      selected: bool,
                      view: Option<TaskView>,
                      cx: &mut Context<Self>| {
            row()
                .id(id("tasks-view", key))
                .debug_selector(move || format!("tasks-view-{key}"))
                .flex_none()
                .cursor_pointer()
                .own_press()
                .child(icon(
                    glyph,
                    desktop::HEADER_ACTION_GLYPH,
                    if selected {
                        palette.ink
                    } else {
                        palette.secondary
                    },
                ))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| match view {
                    Some(view) => this.set_task_view(view, cx),
                    None => this.select_destination(crate::destination::Destination::Agents, cx),
                }))
        };
        let title = SharedString::from(format!("tasks \u{b7} {name}"));
        row()
            .min_w_0()
            .gap(px(space::X7))
            .px(px(space::X12))
            .py(px(space::X6))
            .rounded_full()
            .bg(rgb(palette.well))
            .text_color(rgb(palette.secondary))
            .child(icon(
                Icon::ListChecks,
                desktop::HEADER_ACTION_GLYPH,
                palette.secondary,
            ))
            .child(
                mono_label()
                    .id("tasks-title")
                    .min_w_0()
                    .truncate()
                    .tooltip(hint(title.clone(), palette))
                    .child(title),
            )
            .child(spacer())
            .child(
                div()
                    .id("tasks-summary")
                    .flex_none()
                    .cursor_pointer()
                    .own_press()
                    .mono()
                    .font_weight(FontWeight::MEDIUM)
                    .text_size(px(type_scale::SMALL))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_attention(cx)))
                    .child(SharedString::from(summary.to_owned())),
            )
            .child(button(
                "board",
                Icon::Columns,
                view == TaskView::Board,
                Some(TaskView::Board),
                cx,
            ))
            .child(button(
                "list",
                Icon::Rows,
                view == TaskView::List,
                Some(TaskView::List),
                cx,
            ))
            .child(button("close", Icon::Close, false, None, cx))
    }

    /// The Board and List toggle, Dispatch and, while there are tasks, New task.
    fn tasks_toolbar(
        &mut self,
        view: TaskView,
        new_task: NewTaskPlace,
        connected: bool,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> Div {
        let choice = |key: &'static str,
                      glyph: Icon,
                      text: &'static str,
                      which: TaskView,
                      cx: &mut Context<Self>| {
            let selected = view == which;
            let frame = if selected {
                div().bg(rgb(palette.hover)).rounded(px(control::RADIUS))
            } else {
                div()
            };
            frame
                .id(id("task-view-choice", key))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(space::X6))
                .px(px(space::X12))
                .py(px(space::X6))
                .chrome()
                .font_weight(if selected {
                    FontWeight::BOLD
                } else {
                    FontWeight::SEMIBOLD
                })
                .text_size(px(type_scale::CONTROL))
                .text_color(rgb(if selected { palette.ink } else { palette.muted }))
                .cursor_pointer()
                .own_press()
                .on_click(
                    cx.listener(move |this, _: &ClickEvent, _, cx| this.set_task_view(which, cx)),
                )
                .child(icon(
                    glyph,
                    desktop::INLINE_GLYPH,
                    if selected { palette.ink } else { palette.muted },
                ))
                .child(text)
        };
        row()
            .gap(px(space::X12))
            .min_h(px(layout::TASK_TOOLBAR_HEIGHT))
            .child(
                row()
                    .gap(px(space::X2))
                    .p(px(space::X3))
                    .rounded_full()
                    .bg(rgb(palette.well))
                    .child(choice("board", Icon::Grid, "Board", TaskView::Board, cx))
                    .child(choice("list", Icon::List, "List", TaskView::List, cx)),
            )
            .child(spacer())
            .child(
                select_box(
                    palette,
                    "task-dispatch",
                    Icon::Send,
                    "Dispatch",
                    self.tasks_ui.dispatch_menu,
                )
                .when(!connected, |pill| {
                    pill.opacity(crate::theme::pane_interior::DISABLED_OPACITY)
                })
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if connected {
                        this.toggle_dispatch_menu(cx)
                    }
                })),
            )
            .children(
                (new_task == NewTaskPlace::Toolbar)
                    .then(|| self.new_task_button(connected, palette, cx)),
            )
    }

    /// The ink primary that opens the new-task form.
    fn new_task_button(
        &mut self,
        connected: bool,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        pill("task-new".into(), palette.ink, palette.face)
            .flex()
            .flex_row()
            .items_center()
            .gap(px(space::X5))
            .when(!connected, |pill| {
                // The pill's own press style would brighten a disabled one.
                pill.opacity(crate::theme::pane_interior::DISABLED_OPACITY)
                    .cursor_default()
                    .active(|style| style.opacity(crate::theme::pane_interior::DISABLED_OPACITY))
            })
            .own_press()
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                if connected {
                    this.open_new_task(cx)
                }
            }))
            .child(icon(Icon::Plus, desktop::INLINE_GLYPH, palette.face))
            .child("New task")
            .into_any_element()
    }

    /// What stands where the board would be while the workspace has no tasks.
    fn tasks_empty(
        &mut self,
        palette: &'static Palette,
        connected: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        empty_state(
            palette,
            Some(Icon::ListChecks),
            tasks::EMPTY_TITLE,
            Some(tasks::EMPTY_DETAIL.into()),
        )
        .gap(px(space::X14))
        .child(self.new_task_button(connected, palette, cx))
        .into_any_element()
    }

    /// Who needs the person, each with a way to the pane.
    fn attention_popover(
        &mut self,
        workspace_id: &str,
        surface_height: f32,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.tasks_ui.attention {
            return None;
        }
        let items = self.state.attention_in(workspace_id).to_vec();
        let rows: Vec<AnyElement> = items
            .iter()
            .map(|item| {
                let pane_id = item.pane_id.clone();
                let attention_id = item.attention_id.clone();
                flat_block(palette)
                    .debug_selector(move || format!("attention-row-{attention_id}"))
                    .py(px(space::X12))
                    .gap(px(space::X8))
                    .child(
                        div()
                            .text_size(px(type_scale::CONTROL))
                            .child(SharedString::from(item.message.clone())),
                    )
                    .child(
                        div()
                            .id(id("attention-go", &item.attention_id))
                            .cursor_pointer()
                            .own_press()
                            .font_weight(FontWeight::BOLD)
                            .text_size(px(type_scale::CONTROL))
                            .text_color(rgb(palette.accent))
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.tasks_ui.attention = false;
                                this.select_destination(
                                    crate::destination::Destination::Agents,
                                    cx,
                                );
                                this.focus_pane(&pane_id, window, cx);
                            }))
                            .child("Go to pane"),
                    )
                    .into_any_element()
            })
            .collect();
        Some(
            popover(
                palette,
                (
                    "attention-popover",
                    layout::ATTENTION_POPOVER_WIDTH,
                    space::X18 * 2.0,
                ),
                surface_height,
            )
            .right(px(space::X18))
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.tasks_ui.attention = false;
                cx.notify();
            }))
            .child(
                div()
                    .font_weight(FontWeight::BOLD)
                    .text_size(px(type_scale::BODY))
                    .child(SharedString::from(attention_heading(items.len()))),
            )
            .children(if rows.is_empty() {
                vec![
                    div()
                        .text_color(rgb(palette.secondary))
                        .child("Nothing needs your attention.")
                        .into_any_element(),
                ]
            } else {
                rows
            })
            .into_any_element(),
        )
    }

    /// The tasks that are ready to hand to an agent.
    fn dispatch_popover(
        &mut self,
        held: &[Task],
        surface_height: f32,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.tasks_ui.dispatch_menu {
            return None;
        }
        let refs: Vec<&Task> = held.iter().collect();
        let ready = tasks::ready_to_dispatch(&refs);
        let rows: Vec<AnyElement> = ready
            .iter()
            .map(|task| {
                let (workspace, task_id) = (task.workspace_id.clone(), task.task_id.clone());
                let selector = format!("dispatch-row-{task_id}");
                let busy = self
                    .tasks_ui
                    .is_dispatching(&task.workspace_id, &task.task_id);
                let row =
                    crate::views::menus::item(palette, &task.task_id, tasks::dispatch_label(task))
                        .debug_selector(move || selector.clone());
                if busy {
                    row.opacity(crate::theme::pane_interior::DISABLED_OPACITY)
                        .cursor_default()
                        .into_any_element()
                } else {
                    crate::views::menus::on_pick(row, cx, move |this, cx| {
                        this.dispatch_task(&workspace, &task_id, cx)
                    })
                }
            })
            .collect();
        Some(
            popover(
                palette,
                (
                    "dispatch-popover",
                    layout::ATTENTION_POPOVER_WIDTH,
                    space::X18 * 3.0,
                ),
                surface_height,
            )
            .right(px(space::X18 * 4.0))
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.tasks_ui.dispatch_menu = false;
                cx.notify();
            }))
            .children(if rows.is_empty() {
                vec![crate::views::menus::note(palette, tasks::NO_TASK_READY).into_any_element()]
            } else {
                rows
            })
            .into_any_element(),
        )
    }
}

/// Heading of the attention popover: singular at 1, plural otherwise.
fn attention_heading(count: usize) -> String {
    format!(
        "{count} {} you",
        crate::views::plural(count, "needs", "need")
    )
}

#[cfg(test)]
mod tests {
    use super::attention_heading;

    #[test]
    fn attention_heading_uses_singular_verb_at_one() {
        assert_eq!(attention_heading(1), "1 needs you");
        assert_eq!(attention_heading(2), "2 need you");
    }
}
