#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! The lab drew its first avatar by hand and wrote down where its mouth, its warp regions and its
//! mouth box are. The landmarks of that avatar's nine mouth drawings (numbers, as the lab's own
//! landmark model gave them, `tests/data/lab_avatar_landmarks.json`) must give those places back
//! from the code that derives them for any face.

mod common;

use soyeht_avatar_build::{Inputs, Landmarks, POINTS, build};
use std::collections::VecDeque;

/// The points the file keeps, in the order it keeps them: the oval, the outer and the inner lips,
/// the two eyes and the two brows.
const ORDER: [&[usize]; 7] = [
    &[
        10, 338, 297, 332, 284, 251, 389, 356, 454, 323, 361, 288, 397, 365, 379, 378, 400, 377,
        152, 148, 176, 149, 150, 136, 172, 58, 132, 93, 234, 127, 162, 21, 54, 103, 67, 109,
    ],
    &[
        61, 146, 91, 181, 84, 17, 314, 405, 321, 375, 291, 409, 270, 269, 267, 0, 37, 39, 40, 185,
    ],
    &[
        78, 95, 88, 178, 87, 14, 317, 402, 318, 324, 308, 415, 310, 311, 312, 13, 82, 81, 80, 191,
    ],
    &[
        33, 7, 163, 144, 145, 153, 154, 155, 133, 173, 157, 158, 159, 160, 161, 246,
    ],
    &[
        263, 249, 390, 373, 374, 380, 381, 382, 362, 398, 384, 385, 386, 387, 388, 466,
    ],
    &[107, 66, 105, 63, 70, 46, 53, 52, 65, 55],
    &[336, 296, 334, 293, 300, 276, 283, 282, 295, 285],
];

fn lab_landmarks() -> Vec<Landmarks> {
    let text = include_str!("data/lab_avatar_landmarks.json");
    let file: std::collections::HashMap<String, Vec<[f64; 2]>> =
        serde_json::from_str(text).unwrap();
    ["rest", "closed_MBP", "A", "E", "I", "O", "U", "FV", "LDT"]
        .iter()
        .map(|frame| {
            let mut points = vec![[0.0; 2]; POINTS];
            let indices = ORDER.iter().flat_map(|group| group.iter());
            for (index, point) in indices.zip(&file[*frame]) {
                points[*index] = *point;
            }
            Landmarks { points }
        })
        .collect()
}

fn close(value: f64, lab: f64, tolerance: f64, what: &str) {
    assert!(
        (value - lab).abs() <= tolerance,
        "{what}: {value} against the lab's {lab}"
    );
}

#[test]
fn the_places_of_the_lab_avatar_come_back_from_its_landmarks() {
    // 1024 pixels, as the lab's picture is. The frames are the made-up face's, scaled to it: only
    // the landmarks say where the face is.
    let picture = common::picture(|_, _| None);
    let big = soyeht_avatar_build::Picture::decode(&picture.encode().unwrap())
        .unwrap()
        .shrink(640, 640);
    assert_eq!(big.width, 640);
    let big = {
        let mut out = soyeht_avatar_build::Picture::new(1024, 1024);
        for y in 0..1024 {
            for x in 0..1024 {
                out.set_pixel(x, y, picture.pixel(x * 640 / 1024, y * 640 / 1024));
            }
        }
        out
    };
    let png = big.encode().unwrap();
    let mut finder = common::Fixed(
        lab_landmarks()
            .into_iter()
            .map(Some)
            .collect::<VecDeque<_>>(),
    );
    let mut read = |_: &str| Ok(png.clone());
    let built = build(
        &mut finder,
        Inputs {
            source: &png,
            frame: &mut read,
        },
        |_| (),
    )
    .unwrap();
    let package = &built.package;
    // The box of the nine mouth drawings: the lab's is 300 by 144 (atlas of 3 by 3 cells).
    let atlas = package
        .files
        .iter()
        .find(|f| f.path == "mouth_atlas.png")
        .unwrap();
    close(
        f64::from(atlas.width) / 3.0,
        300.0,
        6.0,
        "the width of a mouth drawing",
    );
    close(
        f64::from(atlas.height) / 3.0,
        144.0,
        4.0,
        "the height of a mouth drawing",
    );
    // The lab's warp regions (`A_REGIONS` of `static/sabio-warp.js`). The lips and the oval are
    // the lab's own measures, the rest are shares of them, so they agree to a few pixels.
    let w = &package.warp;
    close(w.pivot[0], 515.0, 8.0, "pivot x");
    close(w.pivot[1], 650.0, 8.0, "pivot y");
    close(w.zoom_center[1], 560.0, 6.0, "zoom centre y");
    close(w.head.center[1], 385.0, 6.0, "head y");
    close(w.head.radii[0], 370.0, 10.0, "head rx");
    close(w.head.radii[1], 390.0, 10.0, "head ry");
    close(w.head_fade[0], 600.0, 10.0, "head fade from");
    close(w.head_fade[1], 735.0, 12.0, "head fade to");
    close(w.face.center[1], 455.0, 6.0, "face y");
    close(w.face.radii[0], 205.0, 8.0, "face rx");
    close(w.jaw.center[1], 545.0, 4.0, "jaw y");
    close(w.jaw.radii[0], 150.0, 5.0, "jaw rx");
    close(w.cheek.center[1], 470.0, 4.0, "cheek y");
    close(w.cheek.radii[0], 190.0, 6.0, "cheek rx");
    close(w.brows[0].center[0], 430.0, 14.0, "left brow x");
    close(w.brows[1].center[0], 588.0, 8.0, "right brow x");
    close(w.brows[0].radii[0], 78.0, 3.0, "brow rx");
    close(w.chest.from, 640.0, 10.0, "breath from");
    close(w.chest.to, 800.0, 20.0, "breath to");
    assert!(w.brows[0].center[0] < w.brows[1].center[0]);
}
