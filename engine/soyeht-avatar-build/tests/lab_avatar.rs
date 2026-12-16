#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! The lab's first avatar, the Sábio (a hand-drawn illustration; it is the style of every avatar the
//! product ships, ADR 0166), was set up by hand: the lab wrote down where its mouth, its warp
//! regions and its mouth box are. The landmarks of that avatar's nine mouth drawings (numbers, as the
//! lab's own landmark model gave them, `tests/data/lab_avatar_landmarks.json`) must give those places
//! back from the code that derives them for any face. The numbers are the Sábio's own, made with the
//! owner's image pipeline, so they are the project's to keep.

mod common;

use soyeht_avatar_build::{
    BROW_LEFT, BROW_RIGHT, EYE_LEFT, EYE_RIGHT, Inputs, LIPS_IN, LIPS_OUT, Landmarks, OVAL, POINTS,
    build,
};
use std::collections::VecDeque;

/// The points the file keeps, in the order it keeps them: the oval, the outer and the inner lips,
/// the two eyes and the two brows.
const ORDER: [&[usize]; 7] = [
    &OVAL,
    &LIPS_OUT,
    &LIPS_IN,
    &EYE_LEFT,
    &EYE_RIGHT,
    &BROW_LEFT,
    &BROW_RIGHT,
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
