//! The rules that decide whether what a window drew collides with itself, as plain rectangles.
//! They are the cases of `contracts/vectors/layout-overlap.json`, which this audit passes: two
//! drawn marks (a glyph, an icon) that sit on each other, a mark the window or a container cut
//! off, and a mark a pane's body paints outside the pane's slot. A mark is the ink a glyph or an
//! icon paints (its raster box), in points.

use serde_json::Value;

/// A rectangle: origin and size, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    /// The part both rectangles hold, `None` when they only touch or are apart.
    pub fn intersect(&self, other: &Rect) -> Option<Rect> {
        let (x, y) = (self.x.max(other.x), self.y.max(other.y));
        let (right, bottom) = (
            self.right().min(other.right()),
            self.bottom().min(other.bottom()),
        );
        (right > x && bottom > y).then_some(Rect {
            x,
            y,
            w: right - x,
            h: bottom - y,
        })
    }

    pub fn contains(&self, other: &Rect) -> bool {
        self.x <= other.x + EDGE
            && self.y <= other.y + EDGE
            && self.right() + EDGE >= other.right()
            && self.bottom() + EDGE >= other.bottom()
    }
}

/// How far a rectangle may stand outside another and still be inside it, for rounding.
const EDGE: f32 = 0.01;

/// What the window drew at one place: a mark, the area that clips it, and where it sits among
/// the things drawn (a higher order is drawn later, so on top).
#[derive(Clone, Debug)]
pub(super) struct Mark {
    pub rect: Rect,
    pub mask: Rect,
    pub order: u32,
}

/// An opaque shape that hides what was drawn before it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Cover {
    pub rect: Rect,
    pub order: u32,
}

/// A side of a mark.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

impl Side {
    pub fn named(name: &str) -> Option<Side> {
        Some(match name {
            "left" => Side::Left,
            "right" => Side::Right,
            "top" => Side::Top,
            "bottom" => Side::Bottom,
            _ => return None,
        })
    }
}

/// A pane: the slot the layout gave it, and the box its body was laid out in (an agent's
/// transcript, a terminal's screen, an editor's text).
#[derive(Clone, Copy, Debug)]
pub(super) struct Pane {
    pub slot: Rect,
    pub body: Rect,
}

/// The thresholds of the file, in points.
#[derive(Clone, Copy, Debug)]
pub(super) struct Rules {
    /// Two marks that share less than this, across and down, only brush each other.
    pub overlap_minimum: f32,
    /// ... and less than this share of the narrower and the shorter one.
    pub overlap_share: f32,
    /// A mark may stand this far past its clip before it counts as cut off.
    pub clip_tolerance: f32,
}

impl Rules {
    pub fn from_vector(rules: &Value) -> Rules {
        let number = |key: &str| rules[key].as_f64().unwrap_or(0.0) as f32;
        Rules {
            overlap_minimum: number("overlapMinimum"),
            overlap_share: number("overlapShare"),
            clip_tolerance: number("clipTolerance"),
        }
    }
}

/// Whether a shape drawn after `order` hides all of `part`.
fn covered(part: &Rect, order: u32, covers: &[Cover]) -> bool {
    covers
        .iter()
        .any(|cover| cover.order > order && cover.rect.contains(part))
}

/// Whether nothing of a mark is seen: its clip leaves none of it, or a shape drawn later hides
/// what the clip leaves.
#[cfg(test)]
pub(super) fn hidden(mark: &Mark, covers: &[Cover]) -> bool {
    mark.rect
        .intersect(&mark.mask)
        .is_none_or(|seen| covered(&seen, mark.order, covers))
}

/// Indexes of the marks that sit on each other: the part they share is at least the minimum and
/// the share of the smaller mark in both directions, it is not hidden by a shape drawn later over
/// it, and both marks are visible there (inside their clips).
///
/// A mark that a fade touches (`fades`: the gradient a scroller draws over an end that has more
/// behind it) is on its way out of sight and has a control over it on purpose, so it is left out.
pub(super) fn overlaps(
    marks: &[Mark],
    covers: &[Cover],
    fades: &[Rect],
    rules: &Rules,
) -> Vec<(usize, usize)> {
    let faded = |mark: &Mark| {
        fades
            .iter()
            .any(|fade| fade.intersect(&mark.rect).is_some())
    };
    let mut found = Vec::new();
    for (a, first) in marks.iter().enumerate() {
        for (b, second) in marks.iter().enumerate().skip(a + 1) {
            if faded(first) || faded(second) {
                continue;
            }
            let Some(shared) = first.rect.intersect(&second.rect) else {
                continue;
            };
            let across = rules
                .overlap_minimum
                .max(rules.overlap_share * first.rect.w.min(second.rect.w));
            let down = rules
                .overlap_minimum
                .max(rules.overlap_share * first.rect.h.min(second.rect.h));
            if shared.w < across || shared.h < down {
                continue;
            }
            let Some(seen) = shared
                .intersect(&first.mask)
                .and_then(|part| part.intersect(&second.mask))
            else {
                continue;
            };
            if covered(&seen, first.order.min(second.order), covers) {
                continue;
            }
            found.push((a, b));
        }
    }
    found
}

/// The marks a clip cuts through, and on which side: part of the mark lies beyond its clip by more
/// than the tolerance while part of it is still shown. A mark that is wholly cut off is not drawn
/// at all, so none is found here for it. A mark under a fade (`fades`, the gradients a scroller
/// draws over its ends) is scrolled, not cut: the fade says the rest is out of sight on purpose.
/// Only the cuts a scroller never makes count: the sides of a box that is too narrow, and the top
/// or the bottom of the `window` itself. A column that scrolls cuts a line at the top or the
/// bottom of its viewport all the time.
pub(super) fn clipped(
    marks: &[Mark],
    fades: &[Rect],
    window: &Rect,
    rules: &Rules,
) -> Vec<(usize, Side)> {
    let at_window =
        |edge: f32, window_edge: f32| (edge - window_edge).abs() <= rules.clip_tolerance;
    let mut found = Vec::new();
    for (index, mark) in marks.iter().enumerate() {
        let (rect, mask) = (&mark.rect, &mark.mask);
        if fades.iter().any(|fade| fade.intersect(rect).is_some()) {
            continue;
        }
        let beyond = [
            (Side::Left, mask.x - rect.x, true),
            (Side::Right, rect.right() - mask.right(), true),
            (Side::Top, mask.y - rect.y, at_window(mask.y, window.y)),
            (
                Side::Bottom,
                rect.bottom() - mask.bottom(),
                at_window(mask.bottom(), window.bottom()),
            ),
        ];
        found.extend(
            beyond
                .into_iter()
                .filter(|(_, hidden, counts)| *counts && *hidden > rules.clip_tolerance)
                .map(|(side, _, _)| (index, side)),
        );
    }
    found
}

/// The marks drawn in a pane's body that stand outside the pane's slot, as `(mark, pane)`: a body
/// that was moved out of its slot (by a negative margin, a size that grew past the pane) paints
/// over the pane next to it or over the canvas. Only what is seen counts (the part of a mark its
/// clip leaves), and the slot is allowed `clipTolerance` points of rounding.
pub(super) fn spilled(marks: &[Mark], panes: &[Pane], rules: &Rules) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    for (index, pane) in panes.iter().enumerate() {
        let room = Rect {
            x: pane.slot.x - rules.clip_tolerance,
            y: pane.slot.y - rules.clip_tolerance,
            w: pane.slot.w + 2.0 * rules.clip_tolerance,
            h: pane.slot.h + 2.0 * rules.clip_tolerance,
        };
        for (at, mark) in marks.iter().enumerate() {
            let Some(seen) = mark.rect.intersect(&mark.mask) else {
                continue;
            };
            let (x, y) = (seen.x + seen.w / 2.0, seen.y + seen.h / 2.0);
            let inside = x >= pane.body.x
                && x <= pane.body.right()
                && y >= pane.body.y
                && y <= pane.body.bottom();
            if inside && !room.contains(&seen) {
                found.push((at, index));
            }
        }
    }
    found
}

/// The panes whose body was laid out partly outside their slot, as indexes: a body that overflow
/// clips past the last pane paints nothing outside, so `spilled` cannot see it. The slot is
/// allowed `clipTolerance` points of rounding.
pub(super) fn displaced(panes: &[Pane], rules: &Rules) -> Vec<usize> {
    let tolerance = rules.clip_tolerance;
    panes
        .iter()
        .enumerate()
        .filter(|(_, pane)| {
            let (slot, body) = (&pane.slot, &pane.body);
            body.x < slot.x - tolerance
                || body.y < slot.y - tolerance
                || body.right() > slot.right() + tolerance
                || body.bottom() > slot.bottom() + tolerance
        })
        .map(|(index, _)| index)
        .collect()
}
