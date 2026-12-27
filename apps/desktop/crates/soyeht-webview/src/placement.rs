//! Where a page that is a window of its own goes on the screen: the pane's place in the window's
//! client area, in logical pixels, turned into the device pixels of the screen. Pure arithmetic,
//! so the rule is tested on every system.

use crate::{Placement, Rect, WindowHandle};

/// The most a side of a page may take, in device pixels: what the system's web view accepts.
const MAX_SIDE: i32 = 16_384;

/// A rectangle in device pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DeviceRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// Where the window that holds a page goes, and where the page is inside it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Layout {
    /// The part of the screen the page shows in: the pane's area cut to what is on screen.
    pub host: DeviceRect,
    /// The page's whole area in the host's own coordinates, so a pane that is cut shows the
    /// right part of an uncut page.
    pub page: DeviceRect,
    /// False when nothing of the pane is on screen, or the pane is not to show.
    pub shown: bool,
}

fn scale_of(placement: &Placement) -> f64 {
    if placement.scale.is_finite() && placement.scale > 0.0 {
        placement.scale
    } else {
        1.0
    }
}

/// `logical` as device pixels, bounded so that the arithmetic after it cannot overflow.
fn pixels(logical: f64, scale: f64) -> i32 {
    let device = (logical * scale).round();
    if !device.is_finite() {
        return 0;
    }
    let bound = f64::from(MAX_SIDE) * 4.0;
    // The clamp makes the conversion exact.
    #[allow(clippy::cast_possible_truncation)]
    let device = device.clamp(-bound, bound) as i32;
    device
}

fn device(rect: &Rect, scale: f64) -> DeviceRect {
    DeviceRect {
        x: pixels(rect.x, scale),
        y: pixels(rect.y, scale),
        width: pixels(rect.width, scale),
        height: pixels(rect.height, scale),
    }
}

/// `placement` on the screen, given where the window's client area starts there. A page has at
/// least a pixel to lay out for, so a pane that has no room yet still has one.
pub(crate) fn layout(placement: &Placement, client_origin: (i32, i32)) -> Layout {
    let scale = scale_of(placement);
    let pane = device(&placement.page, scale);
    let page_width = pane.width.clamp(1, MAX_SIDE);
    let page_height = pane.height.clamp(1, MAX_SIDE);
    let clip = device(&placement.clip, scale);
    let left = pane.x.max(clip.x);
    let top = pane.y.max(clip.y);
    let right = pane
        .x
        .saturating_add(page_width)
        .min(clip.x.saturating_add(clip.width));
    let bottom = pane
        .y
        .saturating_add(page_height)
        .min(clip.y.saturating_add(clip.height));
    let on_screen = right > left && bottom > top && pane.width > 0 && pane.height > 0;
    let (width, height) = if on_screen {
        (right - left, bottom - top)
    } else {
        (1, 1)
    };
    Layout {
        host: DeviceRect {
            x: client_origin.0.saturating_add(left),
            y: client_origin.1.saturating_add(top),
            width,
            height,
        },
        page: DeviceRect {
            x: pane.x.saturating_sub(left),
            y: pane.y.saturating_sub(top),
            width: page_width,
            height: page_height,
        },
        shown: placement.visible && on_screen,
    }
}

/// What [`ViewCtx::place`] should do with the host window when a placement arrives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PlaceAction {
    /// Apply the placement normally (show on screen or hide).
    Place,
    /// The page just became hidden while a capture is in flight: move it off screen and keep it
    /// visible until the capture ends.
    RevealOffScreen,
    /// The page is already off screen for an in-flight capture: leave the host untouched.
    KeepOffScreen,
}

/// Tracks whether a page is shown on screen and how many captures need it visible, so a hidden
/// page stays off screen and visible across window moves, placements, and overlapping captures.
#[derive(Default, Clone, Copy)]
pub(crate) struct Reveal {
    shown: bool,
    captures: u32,
}

impl Reveal {
    pub(crate) fn is_shown(self) -> bool {
        self.shown
    }

    /// A capture began; returns `true` when the page must now be revealed off screen.
    pub(crate) fn begin_capture(&mut self) -> bool {
        self.captures = self.captures.saturating_add(1);
        !self.shown && self.captures == 1
    }

    /// A capture ended; returns `true` when the page should now be concealed back to its placement.
    pub(crate) fn end_capture(&mut self) -> bool {
        self.captures = self.captures.saturating_sub(1);
        !self.shown && self.captures == 0
    }

    /// A new placement arrived with `shown`; returns how the host window should be updated.
    pub(crate) fn on_place(&mut self, shown: bool) -> PlaceAction {
        let was_shown = self.shown;
        self.shown = shown;
        if shown || self.captures == 0 {
            PlaceAction::Place
        } else if was_shown {
            PlaceAction::RevealOffScreen
        } else {
            PlaceAction::KeepOffScreen
        }
    }
}

/// Which window should receive the foreground when a page loses GPUI focus: its owner window
/// when the page's own host still holds the foreground, and nothing otherwise (another program,
/// another page, or the owner itself already has it).
pub(crate) fn focus_return_target(
    foreground: WindowHandle,
    host: WindowHandle,
    owner: Option<WindowHandle>,
) -> Option<WindowHandle> {
    if foreground.0 == 0 || foreground != host {
        return None;
    }
    owner.filter(|owner| owner.0 != 0 && *owner != host)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    fn placement(page: Rect, clip: Rect, scale: f64) -> Placement {
        Placement {
            window: WindowHandle(0),
            page,
            clip,
            scale,
            visible: true,
        }
    }

    fn whole(width: f64, height: f64) -> Rect {
        rect(0.0, 0.0, width, height)
    }

    #[test]
    fn a_pane_in_view_is_placed_from_the_client_area_in_device_pixels() {
        let pane = rect(100.0, 50.0, 400.0, 300.0);
        let found = layout(&placement(pane, whole(1000.0, 800.0), 1.0), (1000, 200));
        assert_eq!(
            found.host,
            DeviceRect {
                x: 1100,
                y: 250,
                width: 400,
                height: 300
            }
        );
        assert_eq!(
            found.page,
            DeviceRect {
                x: 0,
                y: 0,
                width: 400,
                height: 300
            }
        );
        assert!(found.shown);
    }

    #[test]
    fn a_pane_cut_by_its_stage_shows_the_part_that_is_on_screen_of_an_uncut_page() {
        // The stage shows x from 200 on: the pane starts 80 to the left of it.
        let pane = rect(120.0, 60.0, 400.0, 300.0);
        let clip = rect(200.0, 0.0, 600.0, 500.0);
        let found = layout(&placement(pane, clip, 1.0), (0, 0));
        assert_eq!(
            found.host,
            DeviceRect {
                x: 200,
                y: 60,
                width: 320,
                height: 300
            }
        );
        assert_eq!(
            found.page,
            DeviceRect {
                x: -80,
                y: 0,
                width: 400,
                height: 300
            }
        );
        assert!(found.shown);
    }

    #[test]
    fn a_pane_wholly_outside_its_clip_is_not_shown() {
        let pane = rect(0.0, 0.0, 100.0, 100.0);
        let found = layout(
            &placement(pane, rect(300.0, 0.0, 100.0, 100.0), 1.0),
            (0, 0),
        );
        assert!(!found.shown);
        assert_eq!((found.host.width, found.host.height), (1, 1));
        let mut hidden = placement(pane, whole(500.0, 500.0), 1.0);
        hidden.visible = false;
        assert!(!layout(&hidden, (0, 0)).shown);
    }

    #[test]
    fn a_scaled_screen_multiplies_the_pane_and_rounds_to_a_pixel() {
        let pane = rect(10.5, 0.2, 100.3, 80.0);
        let found = layout(&placement(pane, whole(1000.0, 1000.0), 1.5), (0, 0));
        assert_eq!(
            found.host,
            DeviceRect {
                x: 16,
                y: 0,
                width: 150,
                height: 120
            }
        );
    }

    #[test]
    fn a_pane_with_no_room_still_has_a_pixel_to_lay_out_for() {
        let found = layout(
            &placement(rect(0.0, 0.0, 0.0, -5.0), whole(10.0, 10.0), 1.0),
            (0, 0),
        );
        assert_eq!((found.page.width, found.page.height), (1, 1));
        assert!(!found.shown);
    }

    #[test]
    fn a_scale_that_is_not_a_number_is_one_and_a_huge_pane_is_bounded() {
        let found = layout(
            &placement(whole(1.0e9, 10.0), whole(1.0e9, 100.0), f64::NAN),
            (0, 0),
        );
        assert_eq!((found.page.width, found.page.height), (MAX_SIDE, 10));
    }

    #[test]
    fn a_web_host_returns_focus_to_the_owner_only_when_it_still_holds_the_foreground() {
        let (owner, host, other) = (WindowHandle(10), WindowHandle(20), WindowHandle(30));
        assert_eq!(focus_return_target(host, host, Some(owner)), Some(owner));
        assert_eq!(focus_return_target(owner, host, Some(owner)), None);
        assert_eq!(focus_return_target(other, host, Some(owner)), None);
        assert_eq!(
            focus_return_target(WindowHandle(0), host, Some(owner)),
            None
        );
        assert_eq!(focus_return_target(host, host, None), None);
        assert_eq!(focus_return_target(host, host, Some(WindowHandle(0))), None);
        assert_eq!(focus_return_target(host, host, Some(host)), None);
    }

    #[test]
    fn hidden_web_capture_stays_revealed_until_last_capture_ends() {
        let mut reveal = Reveal::default();
        assert!(!reveal.is_shown());
        assert!(reveal.begin_capture());
        assert!(!reveal.begin_capture());
        assert_eq!(reveal.on_place(false), PlaceAction::KeepOffScreen);
        assert!(!reveal.end_capture());
        assert!(reveal.end_capture());

        assert_eq!(reveal.on_place(true), PlaceAction::Place);
        assert!(reveal.is_shown());
        assert!(!reveal.begin_capture());
        assert_eq!(reveal.on_place(false), PlaceAction::RevealOffScreen);
        assert!(reveal.end_capture());

        assert!(reveal.begin_capture());
        assert_eq!(reveal.on_place(true), PlaceAction::Place);
        assert!(!reveal.end_capture());
    }
}
