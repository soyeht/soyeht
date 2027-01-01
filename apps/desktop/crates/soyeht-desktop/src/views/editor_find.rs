//! The find bar of the editor: the words, the three toggles, how many matches there are and
//! where the current one is, the buttons that step through them, and the one that closes the bar.
//! The engine searches the whole file; the bar only asks.

use super::{
    prelude::*,
    ui::{acting, control_band, hint, owned},
};
use crate::{
    editor_ui::FindBar,
    theme::{Palette, desktop, editor, pane_interior, radius, space, type_scale},
};
use soyeht_protocol::{
    FileFindResult, Pane,
    client_policy::{EDITOR_FIND_WAIT_MS, EDITOR_FIND_WAITING},
};
use std::time::Duration;

/// "3 of 41", "No results", or nothing while there is no count.
fn count(find: &FindBar, result: Option<&FileFindResult>) -> String {
    if find.query.is_empty() {
        return String::new();
    }
    match result {
        Some(result) => match (&result.current, result.total) {
            (Some(current), total) if total > 0 => {
                format!("{} of {total}", u64::from(current.index) + 1)
            }
            _ => "No results".to_owned(),
        },
        None => String::new(),
    }
}

/// One of the toggles of the bar.
#[derive(Clone, Copy)]
enum Toggle {
    Case,
    Word,
    Regex,
}

impl Toggle {
    fn label(self) -> &'static str {
        match self {
            Self::Case => "Aa",
            Self::Word => "ab",
            Self::Regex => ".*",
        }
    }

    fn tip(self) -> &'static str {
        match self {
            Self::Case => "Match case",
            Self::Word => "Match whole word",
            Self::Regex => "Use regular expression",
        }
    }

    fn of(self, find: &mut FindBar) -> &mut bool {
        match self {
            Self::Case => &mut find.case_sensitive,
            Self::Word => &mut find.whole_word,
            Self::Regex => &mut find.regex,
        }
    }
}

/// A button of the bar that steps through the matches or closes the bar.
struct Step {
    glyph: Icon,
    tip: &'static str,
    enabled: bool,
    act: fn(&mut Workbench, &str, &mut Context<Workbench>),
}

impl Workbench {
    /// The bar, when it is open.
    pub(super) fn find_bar(
        &mut self,
        pane: &Pane,
        cx: &mut Context<Self>,
        palette: &'static Palette,
    ) -> Option<AnyElement> {
        let find = self.panes.get(&pane.pane_id)?.editor.find.clone();
        if !find.open {
            return None;
        }
        self.watch_find_wait(&pane.pane_id, cx);
        let search = self
            .state
            .editors
            .file_of_pane(&pane.pane_id)
            .map(|file| &file.search);
        let result = search.and_then(|search| search.result.as_ref());
        let problem = search
            .and_then(|search| search.problem.as_deref())
            .filter(|_| !find.query.is_empty());
        let waiting = search.is_some_and(|search| search.waiting) && !find.query.is_empty();
        let status = find_status(
            &pane.pane_id,
            count(&find, result),
            problem,
            waiting,
            palette,
        );
        let matches = result.is_some_and(|result| result.total > 0);
        let toggles = [Toggle::Case, Toggle::Word, Toggle::Regex]
            .map(|toggle| self.find_toggle(&pane.pane_id, toggle, &find, palette, cx));
        let steps = [
            Step {
                glyph: Icon::ChevronUp,
                tip: "Previous match",
                enabled: matches,
                act: Workbench::find_previous,
            },
            Step {
                glyph: Icon::ChevronDown,
                tip: "Next match",
                enabled: matches,
                act: Workbench::find_next,
            },
            Step {
                glyph: Icon::Close,
                tip: "Close (Esc)",
                enabled: true,
                act: Workbench::find_close,
            },
        ]
        .map(|step| find_step(&pane.pane_id, step, palette, cx));
        Some(
            control_band(palette)
                .child(icon(Icon::Search, desktop::INLINE_GLYPH, palette.secondary))
                .child(find_field(&pane.pane_id, &find, palette, cx))
                .children(toggles)
                .child(status)
                .children(steps)
                .into_any_element(),
        )
    }

    /// Times the wait of each search once, so the bar says when the engine is late.
    fn watch_find_wait(&mut self, pane_id: &str, cx: &mut Context<Self>) {
        let pending = self
            .state
            .editors
            .file_of_pane(pane_id)
            .and_then(|file| Some((file.doc.file_id.clone(), file.search.pending()?)));
        let ui = &mut self.panes.of(pane_id).editor.find;
        if ui.timed == pending {
            return;
        }
        ui.timed.clone_from(&pending);
        let Some((file_id, seq)) = pending else {
            return;
        };
        let pane_id = pane_id.to_owned();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(u64::from(EDITOR_FIND_WAIT_MS)))
                .await;
            let told = this.update(cx, |this, cx| {
                if this
                    .state
                    .editors
                    .file_of_pane_mut(&pane_id)
                    .is_some_and(|file| file.doc.file_id == file_id && file.search_waited(seq))
                {
                    cx.notify();
                }
            });
            if told.is_err() {
                // The window closed meanwhile; there is nothing to say.
            }
        })
        .detach();
    }

    fn find_toggle(
        &mut self,
        pane_id: &str,
        toggle: Toggle,
        find: &FindBar,
        palette: &'static Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut probe = find.clone();
        let on = *toggle.of(&mut probe);
        let color = if on {
            palette.accent
        } else {
            palette.secondary
        };
        row()
            .id(id(&format!("editor-find-{}", toggle.label()), pane_id))
            .flex_none()
            .h(px(editor::FIND_FIELD_HEIGHT))
            .px(px(space::X6))
            .rounded_full()
            .cursor_pointer()
            .own_press()
            .when(on, |chip| chip.bg(rgb(palette.well)))
            .text_color(rgb(color))
            .text_size(px(type_scale::SMALL))
            .font_weight(FontWeight::BOLD)
            .mono()
            .tooltip(hint(toggle.tip(), palette))
            .on_click(owned(
                cx,
                pane_id,
                move |this, pane, _: &ClickEvent, _, cx| {
                    let flag = toggle.of(&mut this.panes.of(pane).editor.find);
                    *flag = !*flag;
                    this.search_changed(pane);
                    cx.notify();
                },
            ))
            .child(toggle.label())
            .into_any_element()
    }
}

/// The end of the bar before its buttons: the count, or why there is none, cut to one line with
/// the whole of it in the tooltip.
pub(super) fn find_status(
    pane_id: &str,
    count: String,
    problem: Option<&str>,
    waiting: bool,
    palette: &'static Palette,
) -> AnyElement {
    let status = div()
        .id(id("editor-find-status", pane_id))
        .min_w(px(desktop::EDITOR_FIND_STATUS_WIDTH))
        .flex()
        .justify_end()
        .mono()
        .text_size(px(type_scale::SMALL));
    let message = problem
        .map(|text| (text, true))
        .or_else(|| waiting.then_some((EDITOR_FIND_WAITING, false)));
    let Some((text, is_error)) = message else {
        return status
            .flex_none()
            .text_color(rgb(palette.secondary))
            .child(count)
            .into_any_element();
    };
    let color = if is_error {
        palette.danger()
    } else {
        palette.secondary
    };
    // The engine's words for a pattern it cannot read take several lines.
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    status
        .flex_1()
        .text_color(rgb(color))
        .tooltip(hint(text.to_owned(), palette))
        .child(div().min_w_0().truncate().child(line))
        .into_any_element()
}

/// The field with the words, which takes the keys when it is clicked.
fn find_field(
    pane_id: &str,
    find: &FindBar,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let words = if find.query.is_empty() {
        div().text_color(rgb(palette.muted)).child("Find")
    } else {
        div()
            .truncate()
            .text_color(rgb(palette.ink))
            .child(SharedString::from(find.query.clone()))
    };
    let caret = div()
        .flex_none()
        .w(px(desktop::EDITOR_CARET_WIDTH))
        .h(px(type_scale::SMALL))
        .bg(rgb(palette.accent));
    row()
        .id(id("editor-find-field", pane_id))
        .flex_1()
        .min_w_0()
        .h(px(editor::FIND_FIELD_HEIGHT))
        .px(px(space::X8))
        .rounded(px(radius::COMPACT))
        .bg(rgb(palette.face))
        .mono()
        .text_size(px(type_scale::SMALL))
        .cursor_text()
        .own_press()
        .on_click(acting(cx, pane_id, Workbench::find_focus))
        .child(words)
        .when(find.focused, |field| field.child(caret))
        .into_any_element()
}

fn find_step(
    pane_id: &str,
    step: Step,
    palette: &'static Palette,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let button = row()
        .id(id(&format!("editor-find-{}", step.tip), pane_id))
        .flex_none()
        .size(px(editor::FIND_FIELD_HEIGHT))
        .justify_center()
        .own_press()
        .tooltip(hint(step.tip, palette))
        .child(icon(step.glyph, desktop::INLINE_GLYPH, palette.secondary));
    if step.enabled {
        button
            .cursor_pointer()
            .on_click(acting(cx, pane_id, step.act))
            .into_any_element()
    } else {
        button
            .opacity(pane_interior::DISABLED_OPACITY)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::super::editor_tabs::tests::open_editor;
    use crate::workbench::Workbench;
    use soyeht_client::{
        Command, Effect, Event,
        editor::{EditorCommand, EditorEvent, keys::Action},
    };
    use soyeht_protocol::TextPosition;

    /// A window with a file open and its find bar searching for "a".
    fn searching(
        cx: &mut gpui::TestAppContext,
        check: impl FnOnce(&mut Workbench, &mut gpui::Context<Workbench>),
    ) {
        let wb = open_editor(cx);
        wb.update(cx, |this, cx| {
            this.open_find("t");
            this.type_in_editor("t", "a", cx);
            check(this, cx);
        });
    }

    #[gpui::test]
    fn find_bar_takes_nothing_while_disk_version_is_shown(cx: &mut gpui::TestAppContext) {
        searching(cx, |this, cx| {
            assert_eq!(this.panes.of("t").editor.find.query, "a");

            let file = this.state.editors.file_of_pane_mut("t").unwrap();
            file.doc.conflicted = true;
            file.compare();
            assert!(file.disk_view().is_some());

            this.type_in_editor("t", "b", cx);
            this.editor_paste("t", "cd", cx);
            assert_eq!(this.panes.of("t").editor.find.query, "a");

            this.close_find("t");
            this.editor_action("t", Action::Find, cx);
            assert!(!this.panes.of("t").editor.find.open);

            this.state
                .editors
                .file_of_pane_mut("t")
                .unwrap()
                .close_compare();
            this.editor_action("t", Action::Find, cx);
            assert!(this.panes.of("t").editor.find.open);
        });
    }

    #[gpui::test]
    fn stepping_find_after_closing_reopens_the_bar(cx: &mut gpui::TestAppContext) {
        searching(cx, |this, cx| {
            this.close_find("t");
            assert!(!this.panes.of("t").editor.find.open);

            this.editor_action("t", Action::FindNext, cx);
            assert!(this.panes.of("t").editor.find.open);
        });
    }

    #[gpui::test]
    fn stepping_find_while_landing_searches_from_the_pending_match(cx: &mut gpui::TestAppContext) {
        searching(cx, |this, _| {
            let file = this.state.editors.file_of_pane("t").unwrap();
            let seq = file.search.pending().unwrap();
            let file_id = file.doc.file_id.clone();
            let revision = file.doc.revision.clone();
            let result = serde_json::from_value(serde_json::json!({
                "revision": revision, "total": 2,
                "current": {"index": 0, "range": {
                    "start": {"line": 4800, "column": 1},
                    "end": {"line": 4800, "column": 4}}},
                "visible": []
            }))
            .unwrap();
            this.state.apply(Event::Editor(EditorEvent::Found {
                seq,
                file_id,
                result,
            }));
            assert!(this.state.editors.file_of_pane("t").unwrap().is_landing());

            let next = this.step_find("t", true);
            let from = next.into_iter().find_map(|effect| match effect {
                Effect::Send(Command::Editor(EditorCommand::Find { from, .. })) => Some(from),
                _ => None,
            });
            assert_eq!(
                from,
                Some(TextPosition {
                    line: 4800,
                    column: 4
                })
            );
        });
    }
}
