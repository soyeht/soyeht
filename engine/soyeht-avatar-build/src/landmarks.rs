//! The 478 points of the face model and the few groups of them the build reads. The numbering is
//! the model's own (MediaPipe Face Landmarker): each list below goes once around its feature.

/// How many points the model gives.
pub const POINTS: usize = 478;

/// The outer contour of the lips: the left corner (61), the lower lip to the right corner (291),
/// then the upper lip back. "Left" and "right" are the picture's.
pub const LIPS_OUT: [usize; 20] = [
    61, 146, 91, 181, 84, 17, 314, 405, 321, 375, 291, 409, 270, 269, 267, 0, 37, 39, 40, 185,
];
/// The inner contour, in the same order as `LIPS_OUT`.
pub const LIPS_IN: [usize; 20] = [
    78, 95, 88, 178, 87, 14, 317, 402, 318, 324, 308, 415, 310, 311, 312, 13, 82, 81, 80, 191,
];
/// The eye that is on the picture's left (the person's right eye), then the other.
pub const EYE_LEFT: [usize; 16] = [
    33, 7, 163, 144, 145, 153, 154, 155, 133, 173, 157, 158, 159, 160, 161, 246,
];
pub const EYE_RIGHT: [usize; 16] = [
    263, 249, 390, 373, 374, 380, 381, 382, 362, 398, 384, 385, 386, 387, 388, 466,
];
/// The two brows, the picture's left one first.
pub const BROW_LEFT: [usize; 10] = [107, 66, 105, 63, 70, 46, 53, 52, 65, 55];
pub const BROW_RIGHT: [usize; 10] = [336, 296, 334, 293, 300, 276, 283, 282, 295, 285];
/// The outline of the face.
pub const OVAL: [usize; 36] = [
    10, 338, 297, 332, 284, 251, 389, 356, 454, 323, 361, 288, 397, 365, 379, 378, 400, 377, 152,
    148, 176, 149, 150, 136, 172, 58, 132, 93, 234, 127, 162, 21, 54, 103, 67, 109,
];

/// The points of one picture, in its pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct Landmarks {
    pub points: Vec<[f64; 2]>,
}

/// A box `[x0, y0, x1, y1]`.
pub type Bounds = [f64; 4];

impl Landmarks {
    pub(crate) fn pick(&self, indices: &[usize]) -> Vec<[f64; 2]> {
        indices.iter().map(|i| self.points[*i]).collect()
    }

    pub(crate) fn bounds(&self, indices: &[usize]) -> Bounds {
        bounds(&self.pick(indices))
    }
}

pub(crate) fn bounds(points: &[[f64; 2]]) -> Bounds {
    points.iter().fold(
        [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ],
        |b, p| {
            [
                b[0].min(p[0]),
                b[1].min(p[1]),
                b[2].max(p[0]),
                b[3].max(p[1]),
            ]
        },
    )
}
