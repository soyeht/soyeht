//! The Copy button of the transcript: a small icon that appears over a message, a code block or a
//! command's output while the pointer is over it, puts its text on the clipboard and shows a check
//! for a moment. The Mac makes the same text selectable (`.textSelection`); here a message and a
//! block are copied whole, and `selectable` text is copied with the keyboard.

use super::ui::{icon_button, id};
use crate::{
    assets::Icon,
    theme::{Palette, pane_interior},
};
use gpui::{
    App, ClickEvent, ClipboardItem, Div, Entity, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, Task, Window,
};
use soyeht_protocol::client_policy::{COPIED_CODE, COPIED_FEEDBACK_MS};
use std::time::Duration;

/// How long the check shows after a copy, the same on every client.
const COPIED_FOR: Duration = Duration::from_millis(COPIED_FEEDBACK_MS);

/// The button for `text`. `key` names it among the buttons of the window.
#[derive(IntoElement)]
struct CopyButton {
    key: SharedString,
    text: SharedString,
    /// What the tooltip says before the copy.
    tip: &'static str,
    palette: &'static Palette,
}

/// Puts `text` on the clipboard and holds the check mark until the newest timer ends.
fn trigger_copy(copied: &Entity<Option<Task<()>>>, text: String, cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(text));
    let weak = copied.downgrade();
    let timer = cx.spawn(async move |cx| {
        cx.background_executor().timer(COPIED_FOR).await;
        // ignored: once the window is gone nobody waits for the check.
        let _ = weak.update(cx, |state, cx| {
            *state = None;
            cx.notify();
        });
    });
    copied.update(cx, |state, cx| {
        *state = Some(timer);
        cx.notify();
    });
}

impl RenderOnce for CopyButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let copied = window.use_keyed_state(self.key.clone(), cx, |_, _| None::<Task<()>>);
        let done = copied.read(cx).is_some();
        let (glyph, tip, color) = if done {
            (Icon::Check, COPIED_CODE, self.palette.success())
        } else {
            (Icon::Copy, self.tip, self.palette.secondary)
        };
        let text = self.text;
        icon_button(id("copy", &self.key), glyph, color, tip, self.palette).on_click(
            move |_: &ClickEvent, _, cx: &mut App| {
                trigger_copy(&copied, text.to_string(), cx);
            },
        )
    }
}

/// `block` with a Copy button of `text` in its top right corner, shown while the pointer is over
/// the block, with `tip` as its tooltip. `inset` is how far the button sits from the corner.
pub(super) fn copyable(
    block: Div,
    key: &str,
    text: impl Into<SharedString>,
    tip: &'static str,
    inset: f32,
    palette: &'static Palette,
) -> Div {
    let group = SharedString::from(format!("copyable-{key}"));
    let button = CopyButton {
        key: SharedString::from(key.to_owned()),
        text: text.into(),
        tip,
        palette,
    };
    block.relative().group(group.clone()).child(
        gpui::div()
            .absolute()
            .top(gpui::px(inset))
            .right(gpui::px(inset))
            .p(gpui::px(pane_interior::TIGHT_SPACING))
            .rounded_full()
            .bg(gpui::rgb(palette.well))
            .opacity(0.0)
            .group_hover(group, |style| style.opacity(1.0))
            .child(button),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{AppContext, TestAppContext};

    #[gpui::test]
    fn second_copy_extends_check_past_first_timer(cx: &mut TestAppContext) {
        let copied = cx.new(|_| None::<Task<()>>);
        let step = COPIED_FOR / 2;
        let checked_after = |cx: &mut TestAppContext, time| {
            cx.executor().advance_clock(time);
            cx.run_until_parked();
            copied.read_with(cx, |state, _| state.is_some())
        };

        cx.update(|cx| trigger_copy(&copied, "first".into(), cx));
        assert!(checked_after(cx, step));
        cx.update(|cx| trigger_copy(&copied, "second".into(), cx));
        assert!(checked_after(cx, step + Duration::from_millis(20)));
        let text = cx.read_from_clipboard().and_then(|item| item.text());
        assert_eq!(text.as_deref(), Some("second"));
        assert!(!checked_after(cx, step));
    }
}
