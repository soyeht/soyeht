//! A made-up face for the tests: a picture with texture and the landmarks of a face drawn on it,
//! the nine mouth drawings and the eight eye frames, all made by code, so no picture of a person
//! is kept in the repository. The model that finds landmarks is replaced by `Fixed`.

#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use soyeht_avatar_build::{Landmarker, Landmarks, POINTS, Picture, Result};
use std::collections::VecDeque;

pub const SIDE: u32 = 640;
pub const CENTRE: [f64; 2] = [320.0, 330.0];
/// The width of the lips of the made-up face, in pixels.
pub const MOUTH: f64 = 120.0;

const LIPS_OUT: [usize; 20] = [
    61, 146, 91, 181, 84, 17, 314, 405, 321, 375, 291, 409, 270, 269, 267, 0, 37, 39, 40, 185,
];
const LIPS_IN: [usize; 20] = [
    78, 95, 88, 178, 87, 14, 317, 402, 318, 324, 308, 415, 310, 311, 312, 13, 82, 81, 80, 191,
];
const EYE_LEFT: [usize; 16] = [
    33, 7, 163, 144, 145, 153, 154, 155, 133, 173, 157, 158, 159, 160, 161, 246,
];
const EYE_RIGHT: [usize; 16] = [
    263, 249, 390, 373, 374, 380, 381, 382, 362, 398, 384, 385, 386, 387, 388, 466,
];
const BROW_LEFT: [usize; 10] = [107, 66, 105, 63, 70, 46, 53, 52, 65, 55];
const BROW_RIGHT: [usize; 10] = [336, 296, 334, 293, 300, 276, 283, 282, 295, 285];
const OVAL: [usize; 36] = [
    10, 338, 297, 332, 284, 251, 389, 356, 454, 323, 361, 288, 397, 365, 379, 378, 400, 377, 152,
    148, 176, 149, 150, 136, 172, 58, 132, 93, 234, 127, 162, 21, 54, 103, 67, 109,
];

/// How open and how wide a drawing of the mouth is: the half width of the lips, the half height of
/// the inner contour (0 is closed) and the thickness of the lips.
#[derive(Clone, Copy)]
pub struct Mouth {
    pub half_width: f64,
    pub opening: f64,
    pub lip: f64,
}

/// The nine drawings, in the order of the shapes.
pub const MOUTHS: [Mouth; 9] = [
    Mouth {
        half_width: 60.0,
        opening: 0.0,
        lip: 9.0,
    },
    Mouth {
        half_width: 58.0,
        opening: 0.0,
        lip: 10.0,
    },
    Mouth {
        half_width: 62.0,
        opening: 26.0,
        lip: 8.0,
    },
    Mouth {
        half_width: 70.0,
        opening: 12.0,
        lip: 7.0,
    },
    Mouth {
        half_width: 74.0,
        opening: 6.0,
        lip: 6.0,
    },
    Mouth {
        half_width: 40.0,
        opening: 18.0,
        lip: 12.0,
    },
    Mouth {
        half_width: 36.0,
        opening: 8.0,
        lip: 12.0,
    },
    Mouth {
        half_width: 62.0,
        opening: 7.0,
        lip: 8.0,
    },
    Mouth {
        half_width: 62.0,
        opening: 15.0,
        lip: 8.0,
    },
];

fn ring(points: &mut [[f64; 2]], indices: &[usize], centre: [f64; 2], rx: f64, ry: f64) {
    let n = indices.len();
    for (k, index) in indices.iter().enumerate() {
        let a = std::f64::consts::TAU * k as f64 / n as f64;
        points[*index] = [centre[0] + rx * a.cos(), centre[1] + ry * a.sin()];
    }
}

/// The 478 points of the made-up face with this mouth: the ones the build reads are placed, the
/// others are on the nose.
pub fn landmarks(mouth: Mouth) -> Landmarks {
    let mut points = vec![[CENTRE[0], CENTRE[1] - 20.0]; POINTS];
    ring(
        &mut points,
        &OVAL,
        [CENTRE[0], CENTRE[1] - 10.0],
        150.0,
        165.0,
    );
    ring(
        &mut points,
        &EYE_LEFT,
        [CENTRE[0] - 70.0, CENTRE[1] - 80.0],
        32.0,
        11.0,
    );
    ring(
        &mut points,
        &EYE_RIGHT,
        [CENTRE[0] + 70.0, CENTRE[1] - 80.0],
        32.0,
        11.0,
    );
    for (side, indices) in [(-1.0, BROW_LEFT), (1.0, BROW_RIGHT)] {
        for (k, index) in indices.iter().enumerate() {
            points[index.to_owned()] = [
                CENTRE[0] + side * (40.0 + 7.0 * k as f64),
                CENTRE[1] - 118.0 - 2.0 * (k as f64 - 4.5).abs(),
            ];
        }
    }
    let mouth_centre = [CENTRE[0], CENTRE[1] + 90.0];
    // The lower lip from the left corner to the right one, then the upper lip back, as the model numbers them.
    let contour = |indices: &[usize; 20], half: f64, height: f64, points: &mut Vec<[f64; 2]>| {
        for (k, index) in indices.iter().enumerate() {
            let (x, y) = if k <= 10 {
                let t = std::f64::consts::PI * k as f64 / 10.0;
                (-half * t.cos(), height * t.sin())
            } else {
                let t = std::f64::consts::PI * (k - 10) as f64 / 10.0;
                (half * t.cos(), -height * t.sin())
            };
            points[*index] = [mouth_centre[0] + x, mouth_centre[1] + y];
        }
    };
    contour(
        &LIPS_OUT,
        mouth.half_width,
        mouth.opening + mouth.lip,
        &mut points,
    );
    contour(
        &LIPS_IN,
        mouth.half_width - mouth.lip * 0.8,
        mouth.opening + 0.5,
        &mut points,
    );
    Landmarks { points }
}

/// A textured picture: a gradient, a fixed pseudo-random speckle (so lining one up with another
/// has something to hold on to) and, on top, whatever `paint` puts there.
pub fn picture(paint: impl Fn(u32, u32) -> Option<[u8; 3]>) -> Picture {
    let mut out = Picture::new(SIDE, SIDE);
    for y in 0..SIDE {
        for x in 0..SIDE {
            let speckle = ((x.wrapping_mul(2654435761) ^ y.wrapping_mul(40503)) >> 7) % 24;
            let base = [
                170 + (x / 12) as u8 % 40 + speckle as u8 / 2,
                120 + (y / 14) as u8 % 40 + speckle as u8,
                100 + ((x + y) / 20) as u8 % 30,
            ];
            out.set_pixel(x, y, paint(x, y).unwrap_or(base));
        }
    }
    out
}

fn inside(x: u32, y: u32, centre: [f64; 2], rx: f64, ry: f64) -> bool {
    ((f64::from(x) - centre[0]) / rx).powi(2) + ((f64::from(y) - centre[1]) / ry).powi(2) <= 1.0
}

/// The source picture: the made-up face with the mouth closed and the eyes open.
pub fn source() -> Picture {
    face(MOUTHS[0], None)
}

/// The picture with a mouth drawn as `mouth` says, and the eyes as `eyes` says (`None` is open).
pub fn face(mouth: Mouth, eyes: Option<f64>) -> Picture {
    let mouth_centre = [CENTRE[0], CENTRE[1] + 90.0];
    picture(|x, y| {
        if inside(
            x,
            y,
            mouth_centre,
            mouth.half_width,
            mouth.opening + mouth.lip,
        ) {
            return Some(
                if inside(
                    x,
                    y,
                    mouth_centre,
                    mouth.half_width - mouth.lip,
                    mouth.opening + 1.0,
                ) {
                    [40, 10, 20]
                } else {
                    [190, 90, 100]
                },
            );
        }
        let lid = eyes?;
        for side in [-1.0, 1.0] {
            if inside(
                x,
                y,
                [CENTRE[0] + side * 70.0, CENTRE[1] - 80.0],
                34.0,
                13.0 * lid.max(0.2),
            ) {
                return Some([60, 40, 30]);
            }
        }
        None
    })
}

/// A frame as an image model would give it back: the picture moved by `shift` pixels, its tone
/// drifted and the whole of it redrawn with a little noise.
pub fn redrawn(frame: &Picture, shift: [f64; 2], drift: [i16; 3]) -> Picture {
    let mut out = Picture::new(frame.width, frame.height);
    for y in 0..frame.height {
        for x in 0..frame.width {
            let p = frame.sample(f64::from(x) - shift[0], f64::from(y) - shift[1]);
            let noise = (((x * 7 + y * 13) % 5) as i16) - 2;
            let c = [0, 1, 2].map(|k| (p[k] as i16 + drift[k] + noise).clamp(0, 255) as u8);
            out.set_pixel(x, y, c);
        }
    }
    out
}

/// A finder that gives the landmarks it was given, one set for each call: the source picture, then
/// the eight mouth drawings.
pub struct Fixed(pub VecDeque<Option<Landmarks>>);

impl Landmarker for Fixed {
    fn landmarks(&mut self, _picture: &Picture) -> Result<Option<Landmarks>> {
        Ok(self.0.pop_front().flatten())
    }
}

/// The finder for the made-up face: the source and then the eight drawings after `rest`.
pub fn finder() -> Fixed {
    Fixed(
        std::iter::once(MOUTHS[0])
            .chain(MOUTHS[1..].iter().copied())
            .map(|m| Some(landmarks(m)))
            .collect(),
    )
}

/// The frames of the made-up face by id, as PNG bytes: the eight mouth drawings and the eight eye frames.
pub fn frames() -> Vec<(String, Vec<u8>)> {
    let mouth_ids = ["closed_MBP", "A", "E", "I", "O", "U", "FV", "LDT"];
    let eye_ids = [
        "half", "left", "right", "up", "down", "upleft", "soft", "blink",
    ];
    let mut out = Vec::new();
    for (id, mouth) in mouth_ids.iter().zip(&MOUTHS[1..]) {
        out.push(((*id).to_owned(), face(*mouth, None).encode().unwrap()));
    }
    for (k, id) in eye_ids.iter().enumerate() {
        let lid = if *id == "blink" {
            0.1
        } else {
            0.3 + 0.1 * k as f64
        };
        out.push((
            (*id).to_owned(),
            face(MOUTHS[0], Some(lid)).encode().unwrap(),
        ));
    }
    out
}
