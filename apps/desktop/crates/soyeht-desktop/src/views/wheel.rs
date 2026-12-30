//! The wheel over a scroller inside a pane: which turns it keeps and which the stage gets.

use gpui::{App, ScrollHandle, ScrollWheelEvent, StatefulInteractiveElement, Styled, Window, px};

/// What a scroller inside a pane does with the wheel. The stage scrolls too when the window is
/// smaller than the panes need, and in GPUI every scroller under the pointer applies a turn of
/// the wheel unless one in front of it stops it. A pane's own scroller therefore stops the turns
/// it uses: a turn down over a transcript, the lines of an editor or a terminal moves that and
/// nothing else, and the stage takes the turns over what does not scroll, and the sideways ones
/// over a scroller that only moves down.
pub trait PaneScroll: StatefulInteractiveElement + Styled + Sized {
    /// Scrolls down, and keeps the turns down for itself.
    fn pane_scroll_y(self) -> Self {
        self.overflow_y_scroll().on_scroll_wheel(keep_wheel)
    }

    /// Scrolls down with `scroll` once what it holds is taller than its room, and only then keeps
    /// the turns down: over a short one they are the stage's.
    fn pane_scroll_overflow(self, scroll: &ScrollHandle) -> Self {
        let handle = scroll.clone();
        self.overflow_y_scroll()
            .track_scroll(scroll)
            .on_scroll_wheel(move |event, window, cx| {
                if handle.max_offset().y > px(0.0) {
                    keep_wheel(event, window, cx);
                }
            })
    }

    /// Scrolls sideways, and keeps every turn for itself (a vertical wheel moves it sideways).
    fn pane_scroll_x(self) -> Self {
        self.overflow_x_scroll().on_scroll_wheel(keep_every_wheel)
    }
}

impl<T: StatefulInteractiveElement + Styled> PaneScroll for T {}

/// Whether a turn of the wheel is down or up rather than sideways: the one a scroller that only
/// moves down uses.
fn turns_down(delta_x: f32, delta_y: f32) -> bool {
    delta_y.abs() >= delta_x.abs()
}

/// Whether `event` is a turn down or up (see [`turns_down`]).
pub fn is_turn_down(event: &ScrollWheelEvent) -> bool {
    let delta = event.delta.pixel_delta(px(1.0));
    turns_down(f32::from(delta.x), f32::from(delta.y))
}

/// The handler of a pane's scroller that moves only down: the turns down are its own and go no
/// further; a sideways one goes on to the stage.
fn keep_wheel(event: &ScrollWheelEvent, _: &mut Window, cx: &mut App) {
    if is_turn_down(event) {
        cx.stop_propagation();
    }
}

/// The handler of a pane's scroller that moves both ways: every turn is its own.
pub fn keep_every_wheel(_: &ScrollWheelEvent, _: &mut Window, cx: &mut App) {
    cx.stop_propagation();
}

#[cfg(test)]
mod tests {
    use super::turns_down;

    #[test]
    fn a_scroller_that_moves_down_keeps_the_turns_down_and_lets_the_sideways_ones_go_on() {
        assert!(turns_down(0.0, 12.0));
        assert!(turns_down(0.0, -12.0));
        assert!(turns_down(3.0, -12.0));
        assert!(turns_down(0.0, 0.0));
        assert!(!turns_down(12.0, 0.0));
        assert!(!turns_down(-12.0, 3.0));
    }
}
