//! The permission card of an agent pane, as the Mac draws it: the request in a flat card with the
//! exact text the person approves (the command, a tool's arguments, the file changes) in wells,
//! Allow as the primary pill, other approvals as secondary pills and rejections in danger text.

use super::{
    agent::pill,
    conflict::approval_button,
    ui::{PaneScroll, Typeface, column, icon, id, row},
};
use crate::{
    agent_keys::permission_handle,
    assets::Icon,
    theme::{Palette, desktop, pane_interior, space},
    workbench::{Workbench, approval::Approval},
};
use gpui::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, ScrollHandle,
    SharedString, Styled, div, px, rgb,
};
use soyeht_client::permission_preview::{self, Kind};
use soyeht_protocol::{
    PermissionFileChange, PermissionOptionKind, PermissionPresentation, PermissionRequest,
};
use std::collections::HashMap;

/// The scroll of each well of a request, by the id of the well.
type Wells = HashMap<String, ScrollHandle>;

/// The fill and ink of an option's pill: the allowing once option in ink, any other approval
/// neutral, a refusal in danger text, and a kind this build does not know neutral too, so it is
/// never read as a grant.
fn tones(kind: &PermissionOptionKind, palette: &'static Palette) -> (u32, u32) {
    match kind {
        PermissionOptionKind::AllowOnce => (palette.ink, palette.face),
        PermissionOptionKind::AllowAlways | PermissionOptionKind::Unknown => {
            (palette.well, palette.ink)
        }
        PermissionOptionKind::RejectOnce | PermissionOptionKind::RejectAlways => {
            (palette.well, palette.danger())
        }
    }
}

type Cx<'a, 'b> = &'a mut Context<'b, Workbench>;

pub(super) fn card(wb: &mut Workbench, req: &PermissionRequest, cx: Cx<'_, '_>) -> AnyElement {
    let palette = wb.theme.palette();
    wb.pane_card_shown(Approval::Permission(req.request_id.clone()), cx);
    let buttons: Vec<AnyElement> = req
        .options
        .iter()
        .map(|option| {
            let (pane_id, request_id, option_id) = (
                req.pane_id.clone(),
                req.request_id.clone(),
                option.option_id.clone(),
            );
            let (fill, ink) = tones(&option.kind, palette);
            let key = id("permission", &format!("{request_id}-{}", option.option_id));
            let handle = permission_handle(wb, &pane_id, &request_id, &option_id, cx);
            let target = Approval::Permission(request_id.clone());
            let answer_opt = option_id.clone();
            let opt_selector = format!("permission-option-{}", option.option_id);
            approval_button(
                pill(key, fill, ink),
                (&handle, "permission-option"),
                (target, option_id),
                palette,
                cx,
                move |this, cx| this.answer_permission(&pane_id, &request_id, &answer_opt, cx),
            )
            .child(
                div()
                    .debug_selector(move || opt_selector)
                    .child(SharedString::from(option.name.clone())),
            )
            .into_any_element()
        })
        .collect();
    let ui = wb.panes.of(&req.pane_id);
    if ui.permission_wells.0 != req.request_id {
        ui.permission_wells.0.clone_from(&req.request_id);
        ui.permission_wells.1.clear();
        ui.permission_scroll = ScrollHandle::new();
    }
    let scroll = ui.permission_scroll.clone();
    let wells = &mut ui.permission_wells.1;
    let content = div()
        .id(id("permission-body", &req.request_id))
        .debug_selector(|| "permission-body".to_owned())
        .w_full()
        .min_w_0()
        .min_h_0()
        .pane_scroll_overflow(&scroll)
        .child(
            column()
                .gap(px(pane_interior::ROW_SPACING))
                .child(
                    div()
                        .debug_selector(|| "permission-title".to_owned())
                        .font_weight(FontWeight::EXTRA_BOLD)
                        .text_size(px(pane_interior::HEADING_POINT_SIZE))
                        .child(SharedString::from(req.title.clone())),
                )
                .children((!req.detail.is_empty()).then(|| {
                    div()
                        .text_size(px(pane_interior::BODY_POINT_SIZE))
                        .text_color(rgb(palette.secondary))
                        .child(SharedString::from(req.detail.clone()))
                }))
                .children(
                    req.presentation
                        .as_ref()
                        .map(|presentation| body(presentation, wells, palette)),
                ),
        );
    column()
        .debug_selector(|| "permission-card".to_owned())
        .min_w_0()
        .min_h_0()
        .gap(px(pane_interior::ROW_SPACING))
        .p(px(pane_interior::CARD_PADDING))
        .rounded(px(pane_interior::CARD_RADIUS))
        .bg(rgb(palette.canvas))
        .child(content)
        .child(
            row()
                .flex_none()
                .flex_wrap()
                .gap(px(pane_interior::COMPACT_SPACING))
                .children(buttons),
        )
        .into_any_element()
}

/// The typed body of a request: the command, the details of how it runs, a tool's arguments and
/// the file changes, one under the other.
fn body(presentation: &PermissionPresentation, wells: &mut Wells, palette: &Palette) -> AnyElement {
    column()
        .gap(px(pane_interior::COMPACT_SPACING))
        .children(
            presentation
                .command
                .as_deref()
                .map(|command| text_box("Command", command, wells, palette)),
        )
        .children(
            presentation
                .execution_details
                .iter()
                .flatten()
                .map(|detail| mono_line(detail, palette.secondary)),
        )
        .children(
            presentation
                .tool_arguments
                .iter()
                .flatten()
                .map(|argument| text_box(&argument.name, &argument.value, wells, palette)),
        )
        .children(
            presentation
                .target_path
                .as_deref()
                .filter(|_| presentation.file_changes.is_empty())
                .map(|path| path_line(path, palette)),
        )
        .children(
            presentation
                .file_changes
                .iter()
                .map(|change| file_change(change, wells, palette)),
        )
        .children(presentation.preview_omitted.then(|| omitted(palette)))
        .into_any_element()
}

/// A line of mono text in a color of the palette.
fn mono_line(text: &str, color: u32) -> AnyElement {
    div()
        .mono()
        .text_size(px(pane_interior::MONO_SMALL_POINT_SIZE))
        .text_color(rgb(color))
        .child(SharedString::from(text.to_owned()))
        .into_any_element()
}

/// A path with the icon of a document before it.
fn path_line(path: &str, palette: &Palette) -> AnyElement {
    row()
        .gap(px(space::X6))
        .child(icon(
            Icon::FileText,
            desktop::INLINE_GLYPH,
            palette.secondary,
        ))
        .child(mono_line(path, palette.secondary))
        .into_any_element()
}

fn omitted(palette: &Palette) -> AnyElement {
    div()
        .text_size(px(pane_interior::CAPTION_POINT_SIZE))
        .text_color(rgb(palette.warning()))
        .child("Diff preview unavailable; inspect the file before allowing.")
        .into_any_element()
}

/// Exact text the person approves, such as a command or one tool argument: a label over a well
/// that shows up to twelve lines and scrolls past them, sideways too, as the text is never wrapped.
fn text_box(label: &str, text: &str, wells: &mut Wells, palette: &Palette) -> AnyElement {
    column()
        .gap(px(space::X6))
        .child(
            div()
                .text_size(px(pane_interior::CAPTION_POINT_SIZE))
                .text_color(rgb(palette.secondary))
                .child(SharedString::from(label.to_owned())),
        )
        .child(well(
            id("permission-text", label),
            permission_preview::line_count(text),
            div()
                .whitespace_nowrap()
                .child(SharedString::from(text.to_owned())),
            wells,
            palette,
        ))
        .into_any_element()
}

/// The path of a changed file and what changes in it, line by line.
fn file_change(change: &PermissionFileChange, wells: &mut Wells, palette: &Palette) -> AnyElement {
    let preview = permission_preview::preview(change);
    column()
        .gap(px(space::X6))
        .child(path_line(&change.path, palette))
        .child(if preview.unavailable {
            omitted(palette)
        } else {
            well(
                id("permission-diff", &change.path),
                preview.rows.len(),
                column()
                    .children(preview.rows.iter().map(|row| {
                        let (mark, color) = match row.kind {
                            Kind::Removed => ("\u{2212}", palette.danger()),
                            Kind::Added => ("+", palette.success()),
                        };
                        div()
                            .text_color(rgb(color))
                            .whitespace_nowrap()
                            .child(SharedString::from(format!("{mark} {}", row.text)))
                    }))
                    .w_full(),
                wells,
                palette,
            )
        })
        .into_any_element()
}

/// A mono well tall enough for `lines` of its text, at most `VISIBLE_LINE_LIMIT`, scrolling past.
fn well(
    key: SharedString,
    lines: usize,
    content: impl IntoElement,
    wells: &mut Wells,
    palette: &Palette,
) -> AnyElement {
    let scroll = wells.entry(key.to_string()).or_default().clone();
    let line = pane_interior::MONO_SMALL_POINT_SIZE * desktop::LINE_HEIGHT_MONO;
    div()
        .id(key)
        .debug_selector(|| "permission-well".to_owned())
        .w_full()
        .max_h(px(permission_preview::visible_lines(lines) as f32 * line
            + 2.0 * pane_interior::COMPACT_SPACING))
        .p(px(pane_interior::COMPACT_SPACING))
        .rounded(px(pane_interior::WELL_RADIUS))
        .bg(rgb(palette.well))
        .pane_scroll_inner(&scroll)
        .mono()
        .text_size(px(pane_interior::MONO_SMALL_POINT_SIZE))
        .child(content)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_permission_option_this_build_does_not_know_is_drawn_neutrally() {
        let palette = crate::theme::ThemeName::NeoMilk.palette();
        let neutral = tones(&PermissionOptionKind::AllowAlways, palette);
        assert_eq!(tones(&PermissionOptionKind::Unknown, palette), neutral);
        assert_ne!(
            tones(&PermissionOptionKind::Unknown, palette),
            (palette.ink, palette.face)
        );
        assert_ne!(
            tones(&PermissionOptionKind::Unknown, palette),
            (palette.well, palette.danger())
        );
        for (kind, expected) in [
            (PermissionOptionKind::AllowOnce, (palette.ink, palette.face)),
            (PermissionOptionKind::AllowAlways, neutral),
            (
                PermissionOptionKind::RejectOnce,
                (palette.well, palette.danger()),
            ),
            (
                PermissionOptionKind::RejectAlways,
                (palette.well, palette.danger()),
            ),
        ] {
            assert_eq!(tones(&kind, palette), expected);
        }
    }
}
