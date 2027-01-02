//! The list: a table of the workspace's tasks, grouped by state, the most urgent first.

use super::chips::{
    comment_count, count_pill, muted_mono, owner_chip, priority_chip, state_chip, status_row,
    task_title,
};
use crate::{
    theme::{Palette, desktop, layout, space, type_scale},
    views::{
        prelude::*,
        ui::{fade_frame, mono_note, rule, tab_stop},
    },
};
use soyeht_client::tasks;
use soyeht_protocol::Task;

/// A column of the table: its heading and how wide it is (the task's own column fills).
const COLUMNS: [(&str, Option<f32>); 7] = [
    ("KEY", Some(layout::TASK_LIST_KEY_WIDTH)),
    ("TASK", None),
    ("STATE", Some(layout::TASK_LIST_STATE_WIDTH)),
    ("PRIORITY", Some(layout::TASK_LIST_PRIORITY_WIDTH)),
    ("OWNER", Some(layout::TASK_LIST_OWNER_WIDTH)),
    ("WORKTREE", Some(layout::TASK_LIST_WORKTREE_WIDTH)),
    ("", Some(layout::TASK_LIST_COMMENTS_WIDTH)),
];

/// A cell of the table in its column.
fn cell(width: Option<f32>) -> Div {
    match width {
        Some(width) => div().w(px(width)).flex_none(),
        None => div()
            .flex_1()
            .min_w(px(layout::TASK_LIST_TITLE_MINIMUM_WIDTH)),
    }
}

impl Workbench {
    pub(super) fn list(
        &mut self,
        cx: &mut Context<Self>,
        tasks: &[Task],
        palette: &'static Palette,
    ) -> AnyElement {
        let refs: Vec<&Task> = tasks.iter().collect();
        let mut groups: Vec<AnyElement> = Vec::new();
        for state in tasks::list_states(&refs) {
            let mut rows: Vec<&Task> = refs.iter().copied().filter(|t| t.state == state).collect();
            if rows.is_empty() {
                continue;
            }
            rows.sort_by(|left, right| tasks::list_order(left, right));
            let count = rows.len();
            let lines: Vec<AnyElement> = rows
                .into_iter()
                .map(|task| self.list_row(task, palette, cx))
                .collect();
            groups.push(
                column()
                    .child(
                        row()
                            .gap(px(space::X8))
                            .pl(px(space::X8))
                            .pr(px(space::X12))
                            .pt(px(space::X8))
                            .pb(px(space::X3))
                            .chrome_bold(type_scale::SMALL)
                            .text_color(rgb(palette.muted))
                            .child(SharedString::from(
                                tasks::state_title(&state).to_uppercase(),
                            ))
                            .child(count_pill(palette, count)),
                    )
                    .children(lines)
                    .into_any_element(),
            );
        }
        let header = row()
            .gap(px(space::X12))
            .px(px(space::X12))
            .pb(px(space::X6))
            .chrome_bold(type_scale::MICRO)
            .text_color(rgb(palette.muted))
            .children(COLUMNS.map(|(name, width)| cell(width).child(name)));
        // The table keeps its width: a narrower panel scrolls it, and its ends fade where more is
        // out of sight.
        let table = column()
            .id("task-list")
            .debug_selector(|| "task-list".to_owned())
            .size_full()
            .overflow_scroll()
            .track_scroll(&self.stage.list_scroll)
            .child(
                column()
                    .flex_none()
                    .w_full()
                    .min_w(px(layout::TASK_LIST_MINIMUM_WIDTH))
                    .child(header)
                    .child(rule(palette.well, desktop::HAIRLINE))
                    .children(groups),
            );
        fade_frame(
            table,
            &self.stage.list_scroll,
            palette,
            crate::views::ground::Ground::Face,
        )
        .min_h_0()
        .into_any_element()
    }

    fn list_row(
        &mut self,
        task: &Task,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (workspace, opened) = (task.workspace_id.clone(), task.task_id.clone());
        let (owner, comments) = self.task_facts(task);
        let line = row()
            .id(id("task-row", &task.task_id))
            .gap(px(space::X12))
            .px(px(space::X12))
            .py(px(space::X5))
            .rounded(px(space::X10))
            .cursor_pointer()
            .hover(|style| style.bg(rgb(palette.well)))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.open_task(&workspace, &opened, cx)
            }))
            .child(cell(COLUMNS[0].1).child(muted_mono(task.task_id.clone(), palette)))
            .child(
                cell(COLUMNS[1].1).child(
                    column()
                        .gap(px(space::X3))
                        .child(task_title(task, palette).truncate())
                        .child(status_row(
                            tasks::indicator(task),
                            tasks::status_line(task),
                            space::X5,
                            None,
                            palette,
                        )),
                ),
            )
            .child(cell(COLUMNS[2].1).child(state_chip(&task.state, palette)))
            .child(cell(COLUMNS[3].1).child(priority_chip(&task.priority, palette)))
            .child(cell(COLUMNS[4].1).child(match owner {
                Some(name) => owner_chip(&name, palette),
                None => dash(palette),
            }))
            .child(
                cell(COLUMNS[5].1).child(
                    mono_note(palette).child(SharedString::from(
                        task.worktree
                            .as_ref()
                            .map_or("\u{2014}".to_owned(), |tree| tree.branch.clone()),
                    )),
                ),
            )
            .child(
                cell(COLUMNS[6].1).children(comments.map(|count| comment_count(count, palette))),
            );
        let reachable = !self.tasks_ui.form_shown() && !self.stage_covered();
        column()
            .child(tab_stop(line, reachable, palette))
            .child(
                div()
                    .mx(px(space::X12))
                    .child(rule(palette.well, desktop::HAIRLINE)),
            )
            .into_any_element()
    }
}

/// A dash where a cell has nothing to say.
fn dash(palette: &Palette) -> Div {
    div()
        .mono()
        .text_size(px(type_scale::SMALL))
        .text_color(rgb(palette.muted))
        .child("\u{2014}")
}
