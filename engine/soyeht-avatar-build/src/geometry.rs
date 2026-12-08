//! Where the parts of this face are, in the picture: the numbers every other step of the build
//! reads, all taken from the landmarks of the source picture.
//!
//! The lab drew its first avatar by hand and wrote its constants down for that one face: a mouth
//! of 122 pixels across, an oval of 323 pixels. Every number below is the lab's, written as a
//! share of one measure of the face that was measured (the width of the lips, the eye-to-mouth
//! distance, the height of the oval), so the first avatar reproduces to within a few pixels
//! (`tests/lab_avatar.rs`) and any other face gets its own. A number in pixels that does not
//! scale with the face is multiplied by `Geometry::scale`.

use crate::error::{Error, Result};
use crate::landmarks::{
    BROW_LEFT, BROW_RIGHT, EYE_LEFT, EYE_RIGHT, LIPS_OUT, Landmarks, OVAL, bounds,
};
use soyeht_avatar::{Chest, MAX_SIDE, Region, Warp};

/// The oval of the lab's first avatar, in pixels: what `Geometry::scale` is the share of.
const REFERENCE_OVAL_HEIGHT: f64 = 323.0;
/// A face whose lips are narrower than this (pixels) is too small for a mouth to be drawn on it.
pub(crate) const SMALLEST_MOUTH: f64 = 40.0;

/// A soft ellipse: the pixels inside are the region and the edge falls off over `feather`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Ellipse {
    pub cx: f64,
    pub cy: f64,
    pub rx: f64,
    pub ry: f64,
    pub feather: f64,
}

/// An eye, from the box of its landmarks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct EyeBox {
    pub cx: f64,
    pub cy: f64,
    pub width: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Geometry {
    /// The face's size over the lab's first avatar's (the heights of their ovals).
    pub scale: f64,
    pub mouth_width: f64,
    pub mouth_centre: [f64; 2],
    pub oval: [f64; 4],
    pub eyes: [EyeBox; 2],
    pub brows: [[f64; 4]; 2],
    pub brow_centres: [[f64; 2]; 2],
}

fn centre(b: [f64; 4]) -> [f64; 2] {
    [(b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0]
}

fn eye_box(landmarks: &Landmarks, indices: &[usize]) -> EyeBox {
    let b = landmarks.bounds(indices);
    let c = centre(b);
    EyeBox {
        cx: c[0],
        cy: c[1],
        width: b[2] - b[0],
    }
}

impl Geometry {
    /// The geometry of the face whose landmarks these are.
    pub(crate) fn of(landmarks: &Landmarks) -> Self {
        let oval = landmarks.bounds(&OVAL);
        let lips = landmarks.bounds(&LIPS_OUT);
        let brow = |indices: &[usize]| {
            let points = landmarks.pick(indices);
            let mean =
                |axis: usize| points.iter().map(|p| p[axis]).sum::<f64>() / points.len() as f64;
            (bounds(&points), [mean(0), mean(1)])
        };
        let (left, left_mean) = brow(&BROW_LEFT);
        let (right, right_mean) = brow(&BROW_RIGHT);
        Self {
            scale: (oval[3] - oval[1]) / REFERENCE_OVAL_HEIGHT,
            mouth_width: lips[2] - lips[0],
            mouth_centre: centre(lips),
            oval,
            eyes: [
                eye_box(landmarks, &EYE_LEFT),
                eye_box(landmarks, &EYE_RIGHT),
            ],
            brows: [left, right],
            brow_centres: [left_mean, right_mean],
        }
    }

    pub(crate) fn oval_height(&self) -> f64 {
        self.oval[3] - self.oval[1]
    }

    pub(crate) fn oval_centre(&self) -> [f64; 2] {
        centre(self.oval)
    }

    pub(crate) fn eye_width(&self) -> f64 {
        (self.eyes[0].width + self.eyes[1].width) / 2.0
    }

    /// Where the mouth changes in a mouth frame (the lab's: 96 by 62 pixels on a 122-pixel mouth).
    pub(crate) fn mouth_ellipse(&self) -> Ellipse {
        Ellipse {
            cx: self.mouth_centre[0],
            cy: self.mouth_centre[1],
            rx: (0.79 * self.mouth_width).round(),
            ry: (0.51 * self.mouth_width).round(),
            feather: (16.0 * self.scale).round(),
        }
    }

    /// Nothing outside this ellipse ever changes in a mouth frame.
    pub(crate) fn mouth_limit(&self) -> Ellipse {
        Ellipse {
            cy: self.mouth_centre[1] + 7.0 * self.scale,
            rx: (1.05 * self.mouth_width).round(),
            ry: (0.66 * self.mouth_width).round(),
            ..self.mouth_ellipse()
        }
    }

    /// The edge of the morph, where the nine drawings of the mouth agree: the lab's 121 by 57
    /// pixels on a 122-pixel mouth, as the half axes `a` and `b`.
    pub(crate) fn boundary(&self) -> Ellipse {
        Ellipse {
            cx: self.mouth_centre[0],
            cy: self.mouth_centre[1] + 1.5 * self.scale,
            rx: (0.99 * self.mouth_width).round(),
            ry: (0.47 * self.mouth_width).round(),
            feather: 0.0,
        }
    }

    /// The crop of every mouth drawing that holds the whole morph, `x, y, width, height` (the
    /// lab's 300 by 144 on a 122-pixel mouth), in the picture's pixels.
    pub(crate) fn mouth_box(&self) -> [f64; 4] {
        let b = self.boundary();
        let (w, h) = (
            (2.46 * self.mouth_width).round(),
            (1.18 * self.mouth_width).round(),
        );
        [(b.cx - w / 2.0).round(), (b.cy - h / 2.0).round(), w, h]
    }

    /// The box of the mouth drawings must lie inside a picture of this size: the atlas holds a
    /// crop of each drawing there.
    pub(crate) fn mouth_box_inside(&self, width: u32, height: u32) -> Result<()> {
        let [x, y, w, h] = self.mouth_box();
        if x < 0.0 || y < 0.0 || x + w > f64::from(width) || y + h > f64::from(height) {
            return Err(Error::FaceNearEdge);
        }
        Ok(())
    }

    /// The crop of the nine drawings, three of them side by side in the atlas, must stay inside what
    /// a picture of a package may be: a face as large as that is refused before any frame is read.
    pub(crate) fn mouth_box_fits(&self) -> Result<()> {
        let [_, _, w, h] = self.mouth_box();
        let side = f64::from(MAX_SIDE);
        if 3.0 * w > side || 3.0 * h > side {
            return Err(Error::FaceTooLarge);
        }
        Ok(())
    }

    /// The two eyes' regions in an eye frame.
    pub(crate) fn eye_ellipses(&self) -> [Ellipse; 2] {
        let width = self.eye_width();
        self.eyes.map(|eye| Ellipse {
            cx: eye.cx.round(),
            cy: eye.cy.round(),
            rx: (0.95 * width + 6.0 * self.scale).round(),
            ry: (0.55 * width).round(),
            feather: (10.0 * self.scale).round(),
        })
    }

    /// The band of the picture that a mouth edit does not touch (the eyes and the forehead), on
    /// which a mouth frame is lined up with the source: `x0, y0, x1, y1`.
    pub(crate) fn mouth_anchor(&self) -> [f64; 4] {
        let margin = 60.0 * self.scale;
        [
            self.eyes[0].cx.min(self.eyes[1].cx) - margin,
            self.eyes[0].cy.min(self.eyes[1].cy) - margin,
            self.eyes[0].cx.max(self.eyes[1].cx) + margin,
            self.mouth_centre[1] - 40.0 * self.scale,
        ]
    }

    /// The strip of nose between the eyes and the mouth, on which an eye frame is lined up.
    pub(crate) fn eye_anchor(&self) -> [f64; 4] {
        let s = self.scale;
        let cx = (self.eyes[0].cx + self.eyes[1].cx) / 2.0;
        [
            cx - 30.0 * s,
            self.eyes[0].cy + 45.0 * s,
            cx + 30.0 * s,
            self.mouth_centre[1] - 55.0 * s,
        ]
    }

    /// Where the pose of the acting layer applies on this face, in the pixels of a picture
    /// `canvas` pixels across (the numbers are the lab's shader's, found from the landmarks).
    pub(crate) fn warp(&self, canvas: (u32, u32)) -> Warp {
        let (w, h) = (f64::from(canvas.0), f64::from(canvas.1));
        let s = self.scale;
        let height = self.oval_height();
        let [ox, oy] = self.oval_centre();
        let chin = self.oval[3];
        let [mx, my] = self.mouth_centre;
        let eye_y = (self.eyes[0].cy + self.eyes[1].cy) / 2.0;
        let d = my - eye_y;
        let region = |center: [f64; 2], radii: [f64; 2], inner: f64| Region {
            center: [center[0].clamp(0.0, w), center[1].clamp(0.0, h)],
            radii: [radii[0].min(w).max(1.0), radii[1].min(h).max(1.0)],
            inner,
        };
        let brow = |i: usize| {
            let b = self.brows[i];
            region(
                [self.brow_centres[i][0], self.brow_centres[i][1] - 3.0 * s],
                [
                    1.63 * (b[2] - b[0]) / 2.0,
                    1.55 * (b[3] - b[1]) / 2.0 + 2.0 * s,
                ],
                0.45,
            )
        };
        let (mut left, mut right) = (brow(0), brow(1));
        if left.center[0] > right.center[0] {
            std::mem::swap(&mut left, &mut right);
        }
        let rows = |a: f64, b: f64| {
            let to = b.clamp(2.0, h);
            [a.clamp(0.0, to - 1.0), to]
        };
        let fade = rows(chin + 0.04 * height, chin + 0.46 * height);
        let breath = rows(chin + 0.16 * height, chin + 0.66 * height);
        let pivot = [ox.clamp(0.0, w), (chin + 0.195 * height).clamp(0.0, h)];
        Warp {
            pivot,
            zoom_center: [(ox + 5.0 * s).clamp(0.0, w), (oy + 134.5 * s).clamp(0.0, h)],
            head: region([ox, oy - 0.125 * height], [370.0 * s, 390.0 * s], 0.74),
            head_fade: fade,
            face: region([ox, eye_y + 0.58 * d], [1.58 * d, 1.65 * d], 0.55),
            brows: [left, right],
            brow_tilt_span: (70.0 * s).min(w),
            jaw: region(
                [mx, my + 0.295 * self.mouth_width],
                [1.23 * self.mouth_width, 0.78 * self.mouth_width],
                0.5,
            ),
            cheek: region(
                [mx, my - 0.31 * self.mouth_width],
                [1.56 * self.mouth_width, 0.45 * self.mouth_width],
                0.3,
            ),
            chest: Chest {
                from: breath[0],
                to: breath[1],
                center_x: pivot[0],
                spread: 0.006,
                rise: (3.6 * s).min(0.02 * h),
            },
        }
    }
}
