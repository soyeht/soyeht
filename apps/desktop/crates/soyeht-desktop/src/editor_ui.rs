//! What the window keeps for an editor pane besides what the engine says about its file: how far
//! the text is scrolled, where it was last drawn, the find bar, and the scroll of the tabs and of
//! the project panel. It hangs off the pane's `PaneUi`, so it goes when the pane closes.

use crate::theme::editor;
use gpui::{Bounds, Pixels, ScrollHandle};

/// The find bar of an editor: the words being searched for, and the toggles.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct FindBar {
    pub open: bool,
    /// Whether typing goes to the bar rather than to the text.
    pub focused: bool,
    pub query: String,
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub regex: bool,
    /// The search whose wait is being timed: its file and its number, which counts in that file.
    pub timed: Option<(String, u64)>,
}

#[derive(Default)]
pub(crate) struct EditorUi {
    /// How far the text is scrolled down and to the right, in points.
    pub top: f32,
    pub left: f32,
    /// Where the text area (lines and gutter) was last drawn, and how many lines fit in it.
    pub bounds: Option<Bounds<Pixels>>,
    pub rows: u32,
    pub columns: u32,
    /// The width of a character and the height of a line, as the text was last drawn.
    pub cell: (f32, f32),
    /// The width of the gutter as it was last drawn.
    pub gutter: f32,
    /// The width of the editor beside its project panel, as it was last laid out: the room the
    /// lines share with the Markdown preview.
    pub area_width: f32,
    /// Where the caret was last drawn, for the input method's candidate window.
    pub caret: Option<Bounds<Pixels>>,
    /// The cells of the longest line in view, to keep the sideways scroll inside the text.
    pub longest: usize,
    /// A drag that selects text is under way.
    pub dragging: bool,
    /// Whether the project panel has the keys that move through it.
    pub tree_focused: bool,
    /// The file the project panel last opened its folders to.
    pub revealed: Option<String>,
    pub find: FindBar,
    pub tabs_scroll: ScrollHandle,
    /// The tab the strip was last scrolled to show, with the place it had and the number of tabs.
    pub tabs_revealed: Option<TabPlace>,
    pub tree_scroll: ScrollHandle,
}

/// Where the active tab stands in its strip: the pane, its place, and how many tabs there are.
/// The strip is scrolled to show the tab again when this changes, and left to the person's own
/// scroll while it does not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TabPlace {
    pub pane_id: String,
    pub index: usize,
    pub count: usize,
}

/// What asking the strip of tabs to show a tab came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reveal {
    /// The tab is already the one that was shown.
    Done,
    /// The strip has not been laid out with its tabs yet: ask again after the next frame.
    NextFrame,
    /// The strip scrolls to the tab as it is painted.
    Scrolled,
}

/// Whether a frame has laid out a strip of `tabs` tabs in `width` points, which is when its
/// scroll handle can place a tab.
fn strip_laid_out(laid_out: usize, width: f32, tabs: usize) -> bool {
    width > 0.0 && laid_out == tabs
}

impl EditorUi {
    /// Scrolls the strip of tabs to the tab at `place`, by the least move that shows all of it,
    /// when it is not the place the strip was last scrolled to. A tab the person scrolled away
    /// from stays where they left it. The scroll handle knows nothing of the strip until a frame
    /// has laid it out with all its tabs, and drops a request made before then, so the request
    /// waits for that frame.
    pub fn reveal_tab(&mut self, place: TabPlace) -> Reveal {
        if self.tabs_revealed.as_ref() == Some(&place) {
            return Reveal::Done;
        }
        let laid_out = self.tabs_scroll.children_count();
        if !strip_laid_out(
            laid_out,
            f32::from(self.tabs_scroll.bounds().size.width),
            place.count,
        ) {
            return Reveal::NextFrame;
        }
        self.tabs_scroll.scroll_to_item(place.index);
        self.tabs_revealed = Some(place);
        Reveal::Scrolled
    }

    /// The height of the whole text, with the room above the first line and below the last.
    pub fn content_height(lines: u32) -> f32 {
        lines as f32 * editor::LINE_HEIGHT + editor::VIEWPORT_VERTICAL_INSET
    }

    /// The first line in view.
    pub fn first_line(&self) -> u32 {
        (self.top / editor::LINE_HEIGHT).max(0.0) as u32
    }

    /// The height of the text area, and the width the text has beside the gutter.
    fn extent(&self) -> (f32, f32) {
        let (width, height) = self.bounds.map_or((0.0, 0.0), |bounds| {
            (f32::from(bounds.size.width), f32::from(bounds.size.height))
        });
        (height, width - self.gutter - 2.0 * editor::TEXT_INSET)
    }

    /// Keeps the vertical scroll inside the text.
    pub fn clamp_top(&mut self, lines: u32) {
        let (viewport, _) = self.extent();
        let height_max = (Self::content_height(lines) - viewport).max(0.0);
        self.top = self.top.clamp(0.0, height_max);
    }

    /// Keeps the scroll inside the text, leaving one cell past the longest line for the caret.
    pub fn clamp(&mut self, lines: u32, longest_line_cells: usize) {
        self.clamp_top(lines);
        let (_, width) = self.extent();
        let width_max = ((longest_line_cells + 1) as f32 * self.cell.0 - width).max(0.0);
        self.left = self.left.clamp(0.0, width_max);
    }

    /// Scrolls so that the line at `line`, in the cell `cell`, is in view.
    pub fn reveal(&mut self, line: u32, cell: usize) {
        let (height, width) = self.extent();
        let y = line as f32 * editor::LINE_HEIGHT;
        if y < self.top {
            self.top = y;
        } else if y + editor::LINE_HEIGHT + editor::VIEWPORT_VERTICAL_INSET > self.top + height {
            self.top = y + editor::LINE_HEIGHT + editor::VIEWPORT_VERTICAL_INSET - height;
        }
        let x = cell as f32 * self.cell.0;
        if x < self.left {
            self.left = x;
        } else if x + self.cell.0 > self.left + width {
            self.left = x + self.cell.0 - width;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, px, size};

    fn ui() -> EditorUi {
        EditorUi {
            bounds: Some(Bounds::new(
                point(px(0.0), px(0.0)),
                size(px(400.0), px(190.0)),
            )),
            cell: (7.0, editor::LINE_HEIGHT),
            gutter: editor::GUTTER_WIDTH,
            ..EditorUi::default()
        }
    }

    fn place(pane: &str, index: usize, count: usize) -> TabPlace {
        TabPlace {
            pane_id: pane.into(),
            index,
            count,
        }
    }

    fn revealed_at_the_fourth_of_five() -> EditorUi {
        EditorUi {
            tabs_revealed: Some(place("e1", 3, 5)),
            ..EditorUi::default()
        }
    }

    #[test]
    fn a_strip_is_laid_out_when_a_frame_drew_every_tab_in_some_width() {
        assert!(strip_laid_out(5, 300.0, 5));
        assert!(!strip_laid_out(0, 0.0, 5), "no frame has drawn it");
        assert!(!strip_laid_out(4, 300.0, 5), "a tab was added since");
        assert!(!strip_laid_out(5, 0.0, 5), "a pane with no room");
    }

    #[test]
    fn the_request_to_scroll_waits_for_the_frame_that_lays_the_strip_out() {
        let mut ui = EditorUi::default();
        assert_eq!(ui.reveal_tab(place("e1", 0, 1)), Reveal::NextFrame);
        assert_eq!(ui.tabs_revealed, None);
    }

    #[test]
    fn a_tab_that_stays_where_it_is_leaves_the_strip_to_the_person() {
        let mut ui = revealed_at_the_fourth_of_five();
        assert_eq!(ui.reveal_tab(place("e1", 3, 5)), Reveal::Done);
    }

    #[test]
    fn a_file_opened_from_the_tree_asks_for_the_scroll_again() {
        let mut ui = revealed_at_the_fourth_of_five();
        // A tab was added, and the pane that shows is the new one or has moved in the strip.
        for next in [place("e1", 3, 6), place("e6", 5, 6), place("e6", 4, 6)] {
            assert_ne!(ui.reveal_tab(next), Reveal::Done);
        }
    }

    #[test]
    fn the_scroll_stays_inside_the_text() {
        let mut ui = ui();
        ui.top = 10_000.0;
        ui.left = 10_000.0;
        ui.clamp(100, 200);
        assert_eq!(ui.top, EditorUi::content_height(100) - 190.0);
        let width = 400.0 - editor::GUTTER_WIDTH - 2.0 * editor::TEXT_INSET;
        assert_eq!(ui.left, 201.0 * 7.0 - width);
        ui.reveal(0, 200);
        ui.clamp(100, 200);
        assert_eq!(ui.left, 201.0 * 7.0 - width);
        ui.top = -5.0;
        ui.left = -5.0;
        ui.clamp(100, 200);
        assert_eq!((ui.top, ui.left), (0.0, 0.0));
        ui.clamp(2, 10);
        assert_eq!((ui.top, ui.left), (0.0, 0.0));
    }

    #[test]
    fn revealing_a_line_scrolls_the_least_that_shows_it() {
        let mut ui = ui();
        ui.reveal(3, 0);
        assert_eq!(ui.top, 0.0);
        ui.reveal(40, 0);
        let bottom =
            40.0 * editor::LINE_HEIGHT + editor::LINE_HEIGHT + editor::VIEWPORT_VERTICAL_INSET;
        assert_eq!(ui.top, bottom - 190.0);
        assert_eq!(ui.first_line(), (ui.top / editor::LINE_HEIGHT) as u32);
        ui.reveal(2, 0);
        assert_eq!(ui.top, 2.0 * editor::LINE_HEIGHT);
        ui.reveal(2, 80);
        assert!(ui.left > 0.0);
        ui.reveal(2, 0);
        assert_eq!(ui.left, 0.0);
    }

    #[test]
    fn the_gutter_vector_is_drawn_with_the_designs_minimum_and_inset() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../../contracts/vectors/editor.json");
        let text = std::fs::read_to_string(path).unwrap();
        let vector: serde_json::Value = serde_json::from_str(&text).unwrap();
        let gutter = &vector["gutterWidth"];
        assert_eq!(gutter["minimum"], f64::from(editor::GUTTER_WIDTH));
        assert_eq!(gutter["inset"], f64::from(editor::TEXT_INSET));
    }

    #[gpui::test]
    fn horizontal_reveal_uses_the_newly_visible_lines_longest_width(cx: &mut gpui::TestAppContext) {
        use crate::{terminal_view::CellSize, workbench::machines::testing};
        use serde_json::json;
        use soyeht_client::{Event, editor::EditorEvent};
        use soyeht_protocol::{FileOpenResult, PaneMode, TextPosition};

        let workbench = testing::window(cx, false);
        let long = "x".repeat(200);
        workbench.update(cx, |this, cx| {
            let mut pane = this.state.pane("t").unwrap().clone();
            pane.pane_id = "e1".into();
            pane.mode = PaneMode::Editor;
            let doc = json!({
                "fileId": "f1", "paneId": "e1", "workspaceId": pane.workspace_id, "path": "a.rs",
                "language": "rust", "revision": "1", "diskRevision": "1",
                "lineCount": 2, "byteCount": "205", "dirty": false,
                "conflicted": false, "watching": true
            });
            let opened: FileOpenResult = serde_json::from_value(json!({
                "file": doc,
                "pane": pane,
                "viewport": {
                    "file": doc, "source": "buffer", "fromLine": 0, "toLine": 2,
                    "lines": [
                        {"line": 0, "text": "a", "highlights": []},
                        {"line": 1, "text": long, "highlights": []}
                    ]
                }
            }))
            .unwrap();
            this.state
                .apply(Event::Editor(EditorEvent::Opened(Box::new(opened))));
            let file = this.state.editors.file_of_pane_mut("e1").unwrap();
            file.place(soyeht_client::editor::selection::Selection::caret(
                TextPosition {
                    line: 1,
                    column: 200,
                },
            ));
            let bounds = Bounds::new(point(px(0.0), px(0.0)), size(px(400.0), px(190.0)));
            let cell = CellSize {
                width: px(7.0),
                height: px(editor::LINE_HEIGHT),
            };
            let frame = this.editor_frame("e1", bounds, (cell, 7.0), cx).unwrap();
            let ui = &this.panes.of("e1").editor;
            assert_eq!(ui.longest, 200);
            assert!(ui.left > 0.0 && frame.offset.0 == ui.left);
        });
    }
}
