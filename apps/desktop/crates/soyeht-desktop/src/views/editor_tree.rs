//! The project panel: the workspace's folder as a tree that lists a folder when it is opened. A
//! single click on a file previews it, a double click keeps its tab; the panel's own keys
//! (arrows, Return, Space) are the editor's (`editor_input`).

use super::{
    prelude::*,
    ui::{acting, hint, icon_button, owned, section_label},
};
use crate::theme::{Palette, desktop, editor, radius, space};
use gpui::{Div, MouseButton};
use soyeht_client::editor::tree::{DisplayRow, Row, TRUNCATED_MESSAGE};

/// Rows drawn beyond the ones in view, so that a wheel turn does not show a gap.
const OVERSCAN: usize = 6;
const WATCHES_CAPPED: &str = "Too many open folders; only the newest ones update automatically.";

/// The slice of rows to build for a scrolled list of `total` rows, clamped to the end of the list
/// when it has shrunk under an older scroll offset.
fn visible_rows(total: usize, top: f32, view: f32, row_height: f32) -> std::ops::Range<usize> {
    if total == 0 || row_height <= 0.0 {
        return 0..0;
    }
    let view = view.max(0.0);
    let max_top = (total as f32 * row_height - view).max(0.0);
    let top = top.clamp(0.0, max_top);
    let first = ((top / row_height) as usize).saturating_sub(OVERSCAN);
    let last = (((top + view) / row_height).ceil() as usize + OVERSCAN).min(total);
    first.min(last)..last
}

/// What one row of the panel is drawn from.
struct Entry<'a> {
    workspace: &'a str,
    row: &'a Row,
    chosen: bool,
    current: bool,
}

/// A line of the panel that is no entry: what the tree leaves out.
fn note(text: &'static str, palette: &'static Palette) -> Div {
    div()
        .px(px(space::X6))
        .text_size(px(editor::FONT_POINT_SIZE))
        .text_color(rgb(palette.muted))
        .child(text)
}

fn truncated_row(depth: usize, palette: &'static Palette) -> AnyElement {
    note(TRUNCATED_MESSAGE, palette)
        .debug_selector(|| "editor-truncated".to_owned())
        .h(px(desktop::EDITOR_PROJECT_ROW_HEIGHT))
        .flex_none()
        .pl(px(indent(depth)))
        .truncate()
        .into_any_element()
}

fn indent(depth: usize) -> f32 {
    space::X6 + depth as f32 * desktop::EDITOR_PROJECT_INDENT
}

impl Workbench {
    /// The panel of `workspace_id`; `pane_id` is the editor it sits in, when it sits in one.
    pub(super) fn project_panel(
        &mut self,
        cx: &mut Context<Self>,
        palette: &'static Palette,
        pane_id: Option<&str>,
        workspace_id: &str,
    ) -> AnyElement {
        let scroll = match pane_id {
            Some(pane) => self.panes.of(pane).editor.tree_scroll.clone(),
            None => self
                .panels
                .tree_scroll
                .entry(workspace_id.to_owned())
                .or_default()
                .clone(),
        };
        let trees = &self.state.editors.trees;
        let rows = trees.display_rows(workspace_id);
        let selected = trees.selection(workspace_id).map(str::to_owned);
        let shows_ignored = trees.show_ignored(workspace_id);
        let watches_capped = trees.watches_capped(workspace_id);
        let active = pane_id
            .and_then(|pane| self.state.editors.file_of_pane(pane))
            .map(|file| file.doc.path.clone());
        // Only the rows in view are built, between two spacers that keep the scroll the size of
        // the whole tree.
        let height = f32::from(scroll.bounds().size.height);
        let row_height = desktop::EDITOR_PROJECT_ROW_HEIGHT;
        let top = (-f32::from(scroll.offset().y)).max(0.0);
        let view = if height > 0.0 {
            height
        } else {
            self.window.height
        };
        let range = visible_rows(rows.len(), top, view, row_height);
        let (first, last) = (range.start, range.end);
        let shown: Vec<AnyElement> = rows
            .get(range)
            .unwrap_or_default()
            .iter()
            .map(|row| match row {
                DisplayRow::Entry(row) => {
                    let entry = Entry {
                        workspace: workspace_id,
                        row,
                        chosen: selected.as_deref() == Some(row.node.path.as_str()),
                        current: active.as_deref() == Some(row.node.path.as_str()),
                    };
                    self.tree_row(&entry, palette, cx)
                }
                DisplayRow::Truncated { depth, .. } => truncated_row(*depth, palette),
            })
            .collect();
        let owner = pane_id.unwrap_or(workspace_id);
        let (eye, eye_tip) = if shows_ignored {
            (Icon::Eye, "Hide files ignored by Git")
        } else {
            (Icon::EyeOff, "Show files ignored by Git")
        };
        let header = row()
            .h(px(row_height))
            .px(px(space::X6))
            .gap(px(space::X6))
            .child(section_label(palette, "FILES").flex_1())
            .child(
                icon_button(
                    id("editor-ignored", workspace_id),
                    eye,
                    palette.muted,
                    eye_tip,
                    palette,
                )
                .on_click(acting(cx, workspace_id, Workbench::toggle_ignored)),
            )
            .children(active.is_some().then(|| {
                icon_button(
                    id("editor-reveal", workspace_id),
                    Icon::Compass,
                    palette.muted,
                    "Reveal the active file",
                    palette,
                )
                .debug_selector(|| "editor-reveal".to_owned())
                .on_click(acting(cx, owner, Workbench::reveal_in_tree))
            }));
        let list = div()
            .id(id("editor-files", owner))
            .flex_1()
            .min_h_0()
            .pane_scroll_y()
            .track_scroll(&scroll)
            .on_mouse_down(
                MouseButton::Left,
                acting(cx, owner, Workbench::tree_pressed),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(div().h(px(first as f32 * row_height)))
                    .children(shown)
                    .child(div().h(px(rows.len().saturating_sub(last) as f32 * row_height))),
            );
        div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(editor::PROJECT_PANEL_WIDTH))
            .h_full()
            .gap(px(space::X2))
            .py(px(space::X10))
            .px(px(space::X8))
            .bg(rgb(palette.canvas))
            .child(header)
            .children(watches_capped.then(|| {
                note(WATCHES_CAPPED, palette).debug_selector(|| "editor-watch-cap".to_owned())
            }))
            .child(list)
            .into_any_element()
    }

    fn tree_row(
        &self,
        entry: &Entry,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let node = &entry.row.node;
        let color = if entry.current {
            palette.accent
        } else if node.ignored {
            palette.muted
        } else {
            palette.ink
        };
        let key = format!("{}/{}", entry.workspace, node.path);
        let tip = if node.ignored {
            format!("{} \u{b7} ignored by Git", node.path)
        } else {
            node.path.clone()
        };
        let chevron = if entry.row.expanded {
            Icon::ChevronDown
        } else {
            Icon::ChevronRight
        };
        let kind = if node.is_directory {
            Icon::Folder
        } else {
            Icon::FileText
        };
        row()
            .id(id("editor-file", &key))
            .h(px(desktop::EDITOR_PROJECT_ROW_HEIGHT))
            .flex_none()
            .pl(px(indent(entry.row.depth)))
            .pr(px(space::X6))
            .gap(px(space::X4))
            .rounded(px(radius::COMPACT))
            .cursor_pointer()
            .when(entry.chosen, |row| row.bg(rgb(palette.well)))
            .when(!entry.chosen, |row| {
                row.hover(|style| style.bg(rgb(palette.hover)))
            })
            .tooltip(hint(tip, palette))
            .on_click(owned(cx, &node.path, Workbench::tree_clicked))
            .child(
                div()
                    .flex_none()
                    .w(px(desktop::EDITOR_PROJECT_INDENT))
                    .children(
                        node.is_directory
                            .then(|| icon(chevron, desktop::CHEVRON_GLYPH, palette.muted)),
                    ),
            )
            .child(icon(
                kind,
                desktop::INLINE_GLYPH,
                if entry.current {
                    palette.accent
                } else {
                    palette.secondary
                },
            ))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .mono()
                    .text_size(px(editor::FONT_POINT_SIZE))
                    .when(entry.current, |name| name.font_weight(FontWeight::BOLD))
                    .text_color(rgb(color))
                    .child(SharedString::from(node.name.clone())),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::visible_rows;
    use crate::{
        destination::Destination,
        workbench::{Workbench, machines::testing},
    };

    #[test]
    fn visible_rows_clamps_to_the_end_when_the_tree_shrinks() {
        let range = visible_rows(20, 1920.0, 240.0, 24.0);
        assert_eq!(range.end, 20);
        assert!(range.start <= 10);
        assert_eq!(visible_rows(5, 1920.0, 240.0, 24.0), 0..5);
        assert_eq!(visible_rows(0, 1920.0, 240.0, 24.0), 0..0);
        assert_eq!(visible_rows(100, 480.0, 240.0, 24.0), 14..36);
    }

    #[gpui::test]
    fn reveal_button_is_drawn_only_when_a_file_is_open(cx: &mut gpui::TestAppContext) {
        let wb = testing::window(cx, false);
        wb.update(cx, |this, cx| {
            this.select_destination(Destination::Editor, cx)
        });
        assert!(!testing::draws(cx, &wb, "editor-reveal"));
        let open = super::super::editor_tabs::tests::open_editor(cx);
        assert!(testing::draws(cx, &open, "editor-reveal"));
    }

    #[gpui::test]
    fn project_panel_renders_truncated_row_and_watch_cap_notice(cx: &mut gpui::TestAppContext) {
        use soyeht_protocol::{
            ProjectEntry, ProjectEntryKind, ProjectTreeListResult, limits::PROJECT_TREE_WATCHES,
        };
        let wb = testing::window(cx, false);
        wb.update(cx, |wb, cx| wb.select_destination(Destination::Editor, cx));
        assert!(!testing::draws(cx, &wb, "editor-truncated"));
        assert!(!testing::draws(cx, &wb, "editor-watch-cap"));

        let list = |this: &mut Workbench, path: &str, folders: &[String], truncated: bool| {
            let workspace = this.panels.tree_scroll.keys().next().cloned().unwrap();
            let entry = |name: &String| ProjectEntry {
                name: name.clone(),
                path: name.clone(),
                kind: ProjectEntryKind::Directory,
                ignored: false,
            };
            let listing = ProjectTreeListResult {
                workspace_id: workspace.clone(),
                path: path.to_owned(),
                entries: folders.iter().map(entry).collect(),
                truncated,
            };
            this.state.editors.trees.listed(&listing, None);
            workspace
        };
        let names: Vec<String> = (0..PROJECT_TREE_WATCHES)
            .map(|i| format!("d{i:04}"))
            .collect();
        wb.update(cx, |this, cx| {
            let workspace = list(this, "", &names, true);
            for name in &names {
                this.state.editors.trees.toggle(&workspace, name);
                list(this, name, &[], false);
            }
            cx.notify();
        });
        // The marker is below the rows in view.
        assert!(testing::draws(cx, &wb, "editor-watch-cap"));
        assert!(!testing::draws(cx, &wb, "editor-truncated"));

        wb.update(cx, |this, cx| {
            list(this, "", &names[..1], true);
            cx.notify();
        });
        assert!(testing::draws(cx, &wb, "editor-truncated"));
        assert!(!testing::draws(cx, &wb, "editor-watch-cap"));
    }
}
