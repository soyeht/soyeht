//! The tab strip of the editor: one tab per file, in the engine's order. The active one is a well;
//! one that is a preview is in italics until its file is edited, and an unsaved file shows a dot
//! where the close button appears when the pointer is over the tab.

use super::{
    prelude::*,
    ui::{acting, hint, icon_button, owned, sideways_scroller_of},
};
use crate::{
    editor_ui::{Reveal, TabPlace},
    theme::{Palette, desktop, editor, space},
};
use gpui::MouseButton;
use soyeht_client::editor::{EditorFile, tabs::is_preview};
use soyeht_protocol::{EditorTab, Pane};

/// The name of the file at the end of a path.
fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

impl Workbench {
    pub(super) fn editor_tabs(
        &mut self,
        cx: &mut Context<Self>,
        palette: &'static Palette,
        pane: &Pane,
    ) -> AnyElement {
        let tabs = self
            .state
            .editors
            .tab_list(&pane.workspace_id, self.state.panes());
        let place = TabPlace {
            pane_id: pane.pane_id.clone(),
            index: tabs
                .iter()
                .position(|tab| tab.pane_id == pane.pane_id)
                .unwrap_or_default(),
            count: tabs.len(),
        };
        let items: Vec<AnyElement> = tabs
            .iter()
            .map(|tab| self.editor_tab(tab, &pane.pane_id, palette, cx))
            .collect();
        let ui = &mut self.panes.of(&pane.pane_id).editor;
        // The active tab is brought into view when it becomes the active one, and when a file is
        // opened beside it, which adds a tab.
        let reveal = ui.reveal_tab(place);
        let scroll = ui.tabs_scroll.clone();
        // The fades at the strip's ends follow the scroll, which moves while this frame paints.
        if reveal != Reveal::Done {
            cx.notify();
        }
        row()
            .h(px(desktop::EDITOR_TAB_BAR_HEIGHT))
            .flex_none()
            .px(px(space::X8))
            .bg(rgb(palette.canvas))
            .child(sideways_scroller_of(
                id("editor-tabs", &pane.pane_id),
                &scroll,
                palette,
                |strip| strip.gap(px(space::X4)).children(items),
            ))
            .into_any_element()
    }

    fn editor_tab(
        &mut self,
        tab: &EditorTab,
        shown: &str,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let file = self.state.editors.file(&tab.file_id);
        let active = tab.pane_id == shown;
        let preview = is_preview(tab, file.map(|file| file.doc.revision.as_str()));
        let dirty = file.is_some_and(EditorFile::is_unsaved);
        let group = id("editor-tab-group", &tab.pane_id);
        let color = if active {
            palette.accent
        } else {
            palette.secondary
        };
        let tip = if preview {
            format!("{} \u{b7} preview", tab.path)
        } else {
            tab.path.clone()
        };
        let weight = if active {
            FontWeight::BOLD
        } else {
            FontWeight::NORMAL
        };
        row()
            .id(id("editor-tab", &tab.pane_id))
            .group(group.clone())
            .h(px(editor::TAB_HEIGHT))
            .flex_none()
            .px(px(space::X12))
            .gap(px(space::X6))
            .rounded_full()
            .cursor_pointer()
            .text_color(rgb(color))
            .when(active, |tab| tab.bg(rgb(palette.well)))
            .when(!active, |tab| {
                tab.hover(|style| style.bg(rgb(palette.hover)))
            })
            .tooltip(hint(tip, palette))
            .on_click(owned(cx, &tab.pane_id, Workbench::tab_clicked))
            .on_mouse_down(
                MouseButton::Middle,
                acting(cx, &tab.pane_id, Workbench::request_close_pane),
            )
            .child(icon(Icon::FileText, desktop::INLINE_GLYPH, color))
            .child(
                div()
                    .mono()
                    .text_size(px(editor::FONT_POINT_SIZE))
                    .font_weight(weight)
                    .when(preview, |name| name.italic())
                    .child(SharedString::from(file_name(&tab.path).to_owned())),
            )
            .child(close_slot(&tab.pane_id, &group, dirty, palette, cx))
            .into_any_element()
    }
}

/// The corner of a tab where an unsaved file shows a dot and the pointer over the tab shows
/// the button that closes it.
fn close_slot(
    pane_id: &str,
    group: &SharedString,
    dirty: bool,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let dot = div()
        .absolute()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .when(dirty, |slot| {
            slot.group_hover(group.clone(), |style| style.opacity(0.0))
                .child(
                    div()
                        .debug_selector(|| "editor-tab-dirty".to_owned())
                        .size(px(desktop::EDITOR_DIRTY_DOT))
                        .rounded_full()
                        .bg(rgb(palette.warning())),
                )
        });
    let close = icon_button(
        id("editor-tab-close", pane_id),
        Icon::Close,
        palette.secondary,
        "Close tab",
        palette,
    )
    .absolute()
    .size_full()
    .justify_center()
    .opacity(0.0)
    .group_hover(group.clone(), |style| style.opacity(1.0))
    .on_click(acting(cx, pane_id, Workbench::request_close_pane));
    div()
        .relative()
        .flex_none()
        .size(px(desktop::EDITOR_TAB_CLOSE_SLOT))
        .child(dot)
        .child(close)
        .into_any_element()
}

#[cfg(test)]
pub(super) mod tests {
    use crate::{destination::Destination, workbench::machines::testing};
    use serde_json::json;
    use soyeht_client::{Event, Snapshot, editor::EditorEvent};
    use soyeht_protocol::EditorSaveFailure;

    pub(in crate::views) fn open_editor(
        cx: &mut gpui::TestAppContext,
    ) -> gpui::Entity<crate::workbench::Workbench> {
        let wb = testing::window(cx, false);
        let doc = json!({
            "fileId": "f", "paneId": "t", "workspaceId": "w", "path": "a.rs", "language": "rust",
            "revision": "1", "diskRevision": "1", "lineCount": 1, "byteCount": "1",
            "dirty": false, "conflicted": false, "watching": true
        });
        let page = json!({
            "file": doc, "source": "buffer", "fromLine": 0, "toLine": 1,
            "lines": [{"line": 0, "text": "a", "highlights": []}]
        });
        wb.update(cx, |this, cx| {
            let shot = Snapshot {
                files: vec![testing::typed(doc)],
                ..testing::snapshot("editor")
            };
            let evs = vec![
                Event::Connected(shot),
                Event::Editor(EditorEvent::Page(Box::new(testing::typed(page)))),
            ];
            testing::tell(this, evs, cx);
            this.select_destination(Destination::Editor, cx);
        });
        wb
    }

    #[gpui::test]
    fn tab_shows_unsaved_dot_for_unsent_keys_and_save_failures(cx: &mut gpui::TestAppContext) {
        for failed in [false, true] {
            let wb = open_editor(cx);
            let window = testing::draw(cx, &wb);
            assert!(window.debug_bounds("editor-tab-dirty").is_none());
            wb.update(window, |this, cx| {
                if !failed {
                    let _ = this.state.editors.insert("t", "x");
                }
                let file = this.state.editors.file_of_pane_mut("t").unwrap();
                if failed {
                    file.save_status.told(EditorSaveFailure::Missing);
                }
                file.doc.dirty = false;
                cx.notify();
            });
            window.run_until_parked();
            assert!(window.debug_bounds("editor-tab-dirty").is_some());
        }
    }
}
