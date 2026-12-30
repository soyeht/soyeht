//! The composer's "/" list: a flat card that floats above the composer card, as wide as it, with
//! a row for each skill and command that matches what is written. The chosen row sits on the
//! well; the keys and the choice are `slash_ui`'s, the rows and their order the client's.

use super::{cards::caption, prelude::*, ui::bounds_probe};
use crate::theme::{Palette, menu, pane_interior, pane_layout};
use gpui::{Stateful, deferred};
use soyeht_client::slash::{Source, Suggestion};

impl Workbench {
    /// The list above the composer card of `pane_id`, to be a child of that (relative) card.
    /// Nothing while there are no rows.
    pub(super) fn slash_list(
        &mut self,
        rows: &[Suggestion],
        palette: &'static Palette,
        pane_id: &str,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        if rows.is_empty() {
            if let Some(ui) = self.panes.get_mut(pane_id) {
                ui.slash_scrolled = None;
            }
            return None;
        }
        let chosen = self.slash_selection(pane_id, rows);
        let (scroll, composer_top) = {
            let ui = self.panes.of(pane_id);
            if ui.slash_scrolled != chosen {
                ui.slash_scrolled = chosen;
                if let Some(index) = chosen {
                    ui.slash_scroll.scroll_to_item(index);
                }
            }
            (ui.slash_scroll.clone(), ui.composer_top)
        };
        let top =
            composer_top.unwrap_or(self.window.height - pane_layout::AGENT_COMPOSER_FIXTURE_HEIGHT);
        let max_height = (top - 2.0 * pane_interior::COMPACT_SPACING).clamp(0.0, menu::MAX_HEIGHT);
        let rows = rows.iter().enumerate().map(|(index, suggestion)| {
            let (owner, picked) = (pane_id.to_owned(), suggestion.clone());
            let is_chosen = chosen == Some(index);
            slash_row(suggestion, is_chosen, palette)
                .id(id("slash-row", &format!("{pane_id}-{}", suggestion.name)))
                .when(is_chosen, |row| {
                    row.debug_selector(|| "slash-chosen".to_owned())
                })
                .cursor_pointer()
                .own_press()
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.choose_slash(&owner, &picked, cx);
                    this.focus_input(&owner, window, cx);
                }))
        });
        // Deferred, so that it paints over the transcript above the card; absolute, so that the
        // card's own height does not change.
        let list = column()
            .id(id("slash-list", pane_id))
            .debug_selector(|| "slash-list".to_owned())
            .absolute()
            .left_0()
            .right_0()
            .bottom_full()
            .mb(px(pane_interior::COMPACT_SPACING))
            .max_h(px(max_height))
            .pane_scroll_y()
            .track_scroll(&scroll)
            .p(px(pane_interior::TIGHT_SPACING))
            .rounded(px(pane_interior::CARD_RADIUS))
            .bg(rgb(palette.face))
            .border(px(pane_interior::SEPARATOR_WIDTH))
            .border_color(rgb(palette.well))
            .occlude()
            .children(rows);
        Some(deferred(list))
    }
}

/// Reports the composer's top edge in window coordinates so the "/" list fits above it and
/// re-scrolls its chosen row whenever that space changes.
pub(super) fn composer_top_probe(
    workbench: gpui::Entity<Workbench>,
    pane_id: String,
) -> impl IntoElement {
    bounds_probe(move |bounds, cx| {
        let top = f32::from(bounds.origin.y);
        workbench.update(cx, |this, cx| {
            let Some(ui) = this.panes.get_mut(&pane_id) else {
                return;
            };
            if ui.composer_top.is_none_or(|was| (was - top).abs() >= 1.0) {
                ui.composer_top = Some(top);
                ui.slash_scrolled = None;
                cx.notify();
            }
        });
    })
}

/// One row: `/name`, what the command takes, its description, and "Skill" at the end for a
/// Soyeht skill.
fn slash_row(suggestion: &Suggestion, chosen: bool, palette: &Palette) -> Stateful<Div> {
    let skill = matches!(suggestion.source, Source::Skill(_));
    row()
        .id("slash-row")
        .gap(px(pane_interior::COMPACT_SPACING))
        .px(px(pane_interior::COMPACT_SPACING))
        .py(px(pane_interior::ROW_VERTICAL_PADDING))
        .rounded(px(pane_interior::WELL_RADIUS))
        .when_chosen(chosen, palette)
        .flex_none()
        .child(
            div()
                .flex_none()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(palette.ink))
                .child(SharedString::from(format!("/{}", suggestion.name))),
        )
        .children(
            suggestion
                .hint
                .as_deref()
                .map(|hint| caption(palette.muted, hint.to_owned()).flex_none()),
        )
        .child(
            caption(palette.secondary, suggestion.detail.clone())
                .flex_1()
                .min_w_0()
                .truncate(),
        )
        .children(skill.then(|| caption(palette.accent, "Skill").flex_none()))
}

trait Chosen: Styled + Sized {
    /// The chosen row sits on the well.
    fn when_chosen(self, chosen: bool, palette: &Palette) -> Self {
        if chosen {
            self.bg(rgb(palette.well))
        } else {
            self
        }
    }
}

impl<T: Styled> Chosen for T {}
