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

    /// Scrolls both ways with `scroll` inside another vertical scroller: keeps sideways turns,
    /// and keeps vertical turns while `scroll` still had room in the turn's direction before this
    /// turn; at an end (or when it does not overflow vertically) a vertical turn goes on to what
    /// holds it.
    fn pane_scroll_inner(self, scroll: &ScrollHandle) -> Self {
        let handle = scroll.clone();
        // GPUI's own scroll handler moves `handle` before this listener runs, so remember where
        // the scroller stood before the turn to tell whether this turn still had room to move it.
        let before = std::cell::Cell::new(f32::from(scroll.offset().y));
        self.overflow_scroll()
            .track_scroll(scroll)
            .on_scroll_wheel(move |event, _, cx| {
                let was = before.replace(f32::from(handle.offset().y));
                let delta = event.delta.pixel_delta(px(1.0));
                let (dx, dy) = (f32::from(delta.x), f32::from(delta.y));
                let keep =
                    !turns_down(dx, dy) || can_scroll_y(dy, was, f32::from(handle.max_offset().y));
                if keep {
                    cx.stop_propagation();
                }
            })
    }

    /// Scrolls sideways, and keeps every turn for itself (a vertical wheel moves it sideways).
    fn pane_scroll_x(self) -> Self {
        self.overflow_x_scroll().on_scroll_wheel(keep_every_wheel)
    }
}

impl<T: StatefulInteractiveElement + Styled> PaneScroll for T {}

/// How far from an end a scroller must be before a turn in that direction still moves it.
const EDGE_SLACK: f32 = 0.5;

/// Whether a vertical scroller at `offset_y` (in `[-max_y, 0]`) still has room in `delta_y`'s
/// direction.
fn can_scroll_y(delta_y: f32, offset_y: f32, max_y: f32) -> bool {
    (delta_y < 0.0 && offset_y + max_y > EDGE_SLACK) || (delta_y > 0.0 && offset_y < -EDGE_SLACK)
}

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
    use super::{can_scroll_y, turns_down};

    #[test]
    fn a_scroller_that_moves_down_keeps_the_turns_down_and_lets_the_sideways_ones_go_on() {
        assert!(turns_down(0.0, 12.0));
        assert!(turns_down(0.0, -12.0));
        assert!(turns_down(3.0, -12.0));
        assert!(turns_down(0.0, 0.0));
        assert!(!turns_down(12.0, 0.0));
        assert!(!turns_down(-12.0, 3.0));
    }

    #[test]
    fn an_inner_scroller_keeps_vertical_turns_only_while_it_has_room_in_that_direction() {
        // Non-overflowing: never keeps.
        assert!(!can_scroll_y(-12.0, 0.0, 0.0));
        assert!(!can_scroll_y(12.0, 0.0, 0.0));
        // At top with overflow below: keeps down, passes up.
        assert!(can_scroll_y(-12.0, 0.0, 80.0));
        assert!(!can_scroll_y(12.0, 0.0, 80.0));
        // Middle: keeps both.
        assert!(can_scroll_y(-12.0, -40.0, 80.0));
        assert!(can_scroll_y(12.0, -40.0, 80.0));
        // At bottom: passes down, keeps up.
        assert!(!can_scroll_y(-12.0, -80.0, 80.0));
        assert!(can_scroll_y(12.0, -80.0, 80.0));
    }
}
