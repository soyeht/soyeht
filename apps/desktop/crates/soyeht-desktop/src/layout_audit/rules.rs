//! The rules that decide whether what a window drew collides with itself, as plain rectangles.
//! They are the cases of `contracts/vectors/layout-overlap.json`, which every client's audit
//! passes: two drawn marks (a glyph, an icon) that sit on each other, and a mark the window or
//! a container cut off. A mark is the ink a glyph or an icon paints (its raster box), in points.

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

    fn contains(&self, other: &Rect) -> bool {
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
            let lower = first.order.min(second.order);
            if covers
                .iter()
                .any(|cover| cover.order > lower && cover.rect.contains(&seen))
            {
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
