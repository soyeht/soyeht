#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! The build of a made-up face, end to end but for the model that finds landmarks: the package it
//! makes passes the loader of `soyeht-avatar`, draws the source where nothing changed, and keeps
//! its promises about frames that moved.

mod common;

use common::{SIDE, finder, frames, redrawn, source};
use soyeht_avatar::{AssetInfo, ErrorKind, Package, Shape, png_size};
use soyeht_avatar_build::{Built, Error, Inputs, Landmarks, Progress, build};
use std::collections::{HashMap, VecDeque};

fn run(frames: HashMap<String, Vec<u8>>, source: &[u8]) -> Result<(Built, Vec<Progress>), Error> {
    let mut steps = Vec::new();
    let mut read = |id: &str| {
        frames
            .get(id)
            .cloned()
            .ok_or_else(|| Error::MissingFrame(id.to_owned()))
    };
    let built = build(
        &mut finder(),
        Inputs {
            source,
            frame: &mut read,
        },
        |step| steps.push(step),
    )?;
    Ok((built, steps))
}

fn made_up() -> (Built, Vec<Progress>) {
    run(frames().into_iter().collect(), &source().encode().unwrap()).unwrap()
}

#[test]
fn the_package_of_a_face_loads_and_the_rest_drawing_is_the_source() {
    let (built, steps) = made_up();
    built.check().unwrap();
    // The package is read back the way a client reads a folder: the document and the sizes.
    let document = String::from_utf8(built.document().unwrap()).unwrap();
    let package = Package::load(&document, &built.assets()).unwrap();
    assert_eq!(package.canvas.width, SIDE);
    assert_eq!(package.eyes.len(), 8);
    // In the rest drawing every vertex reads the place of the atlas it stands on: a mouth at
    // rest is the source picture, whatever the mesh looks like.
    let (atlas_w, atlas_h) = (
        f64::from(
            package
                .files
                .iter()
                .find(|f| f.path == "mouth_atlas.png")
                .unwrap()
                .width,
        ),
        f64::from(
            package
                .files
                .iter()
                .find(|f| f.path == "mouth_atlas.png")
                .unwrap()
                .height,
        ),
    );
    let skin = &package.mouth.parts[0].shapes[0];
    assert_eq!(skin.id, Shape::Rest.id());
    let (x0, y0) = (
        skin.positions[0] - skin.uvs.as_ref().unwrap()[0] * atlas_w,
        skin.positions[1] - skin.uvs.as_ref().unwrap()[1] * atlas_h,
    );
    for part in &package.mouth.parts {
        let rest = &part.shapes[0];
        let Some(uvs) = &rest.uvs else { continue };
        for (p, uv) in rest.positions.chunks(2).zip(uvs.chunks(2)) {
            assert!(
                (p[0] - x0 - uv[0] * atlas_w).abs() < 0.05,
                "{:?} {:?}",
                p,
                uv
            );
            assert!((p[1] - y0 - uv[1] * atlas_h).abs() < 0.05);
        }
    }
    // The steps count up to the total and end with the package.
    assert!(steps.windows(2).all(|w| w[1].done == w[0].done + 1));
    let last = steps.last().unwrap();
    assert_eq!((last.stage, last.done), ("package", last.total));
}

#[test]
fn the_same_inputs_make_the_same_package() {
    let (one, _) = made_up();
    let (other, _) = made_up();
    assert_eq!(one.hash().unwrap(), other.hash().unwrap());
    assert_eq!(one.hash().unwrap().len(), 64);
}

#[test]
fn the_mouth_model_has_the_lab_topology_and_a_closed_mouth_has_no_inner_picture() {
    let (built, _) = made_up();
    let counts: Vec<(String, usize)> = built
        .package
        .mouth
        .parts
        .iter()
        .map(|p| (format!("{:?}", p.id), p.triangles.len() / 3))
        .collect();
    assert_eq!(
        counts,
        [
            ("Skin".to_owned(), 160),
            ("Lips".to_owned(), 120),
            ("Inner".to_owned(), 60)
        ]
    );
    let inner = &built.package.mouth.parts[2];
    assert!(inner.hide_when_empty);
    for shape in &inner.shapes {
        let closed = shape.id == "rest" || shape.id == "closed_MBP";
        assert_eq!(shape.uvs.is_none(), closed, "{}", shape.id);
    }
    // The skin fades out at its far ring: the vertices of the feather are clear.
    let alphas = built.package.mouth.parts[0].alphas.as_ref().unwrap();
    assert_eq!(alphas.iter().filter(|a| **a == 0.0).count(), 20);
}

#[test]
fn frames_that_moved_and_drifted_are_put_back_on_the_source() {
    let clean: HashMap<String, Vec<u8>> = frames().into_iter().collect();
    let raw: HashMap<String, Vec<u8>> = clean
        .iter()
        .map(|(id, bytes)| {
            let picture = soyeht_avatar_build::Picture::decode(bytes).unwrap();
            let moved = redrawn(&picture, [3.4, -2.3], [5, -3, 4]);
            (id.clone(), moved.encode().unwrap())
        })
        .collect();
    let source = source().encode().unwrap();
    let (built, _) = run(raw, &source).unwrap();
    for frame in &built.frames {
        assert!(
            (frame.shift[0] - 3.4).abs() < 0.15,
            "{} {:?}",
            frame.id,
            frame.shift
        );
        assert!(
            (frame.shift[1] + 2.3).abs() < 0.15,
            "{} {:?}",
            frame.id,
            frame.shift
        );
    }
    // Outside the part a frame is about, the package is the source: the atlas cell of a drawing
    // differs from the rest cell only where the drawing's mouth is, and the eye patch covers the eyes.
    for patch in &built.package.eyes {
        let [x, y, w, h] = patch.rect;
        assert!(w < 400 && h < 120, "{} {:?}", patch.id, patch.rect);
        assert!(
            y > 150 && y + h < 330 && x > 150 && x + w < 500,
            "{} {:?}",
            patch.id,
            patch.rect
        );
    }
    built.check().unwrap();
}

#[test]
fn a_package_is_written_in_one_step_into_an_empty_or_earlier_build_folder_and_never_into_a_persons()
{
    let (built, _) = made_up();
    let refused =
        |built: &Built, folder: &std::path::Path| built.write(folder).err().map(|e| e.kind());
    let parent = soyeht_platform::testing::scratch_dir("avatar-build-write");
    let folder = parent.join("package");
    built.write(&folder).unwrap();
    let document = std::fs::read_to_string(folder.join("avatar.json")).unwrap();
    let assets: Vec<AssetInfo> = built
        .package
        .files
        .iter()
        .map(|f| {
            let bytes = std::fs::read(folder.join(&f.path)).unwrap();
            AssetInfo {
                path: f.path.clone(),
                bytes: bytes.len() as u64,
                size: png_size(&bytes),
            }
        })
        .collect();
    assert!(Package::load(&document, &assets).is_ok());
    // Into a place whose folders are not there yet, as a first build is.
    let elsewhere = soyeht_platform::testing::scratch_dir("avatar-build-write-new");
    built.write(&elsewhere.join("new/folders/package")).unwrap();
    assert!(elsewhere.join("new/folders/package/avatar.json").is_file());
    // Again over what the build made: it is replaced, and nothing is left beside it.
    built.write(&folder).unwrap();
    let names = |dir: &std::path::Path| -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    };
    assert_eq!(names(&parent), ["package"]);
    // A folder of the person's, an empty one and one with a document of another format.
    let mine = parent.join("mine");
    std::fs::create_dir(&mine).unwrap();
    std::fs::write(mine.join("base.png"), b"my picture").unwrap();
    assert_eq!(refused(&built, &mine), Some("out_not_empty"));
    assert_eq!(std::fs::read(mine.join("base.png")).unwrap(), b"my picture");
    std::fs::write(mine.join("avatar.json"), br#"{"format":"another"}"#).unwrap();
    assert_eq!(refused(&built, &mine), Some("out_not_empty"));
    assert_eq!(names(&mine), ["avatar.json", "base.png"]);
    let empty = parent.join("empty");
    std::fs::create_dir(&empty).unwrap();
    built.write(&empty).unwrap();
    assert!(empty.join("avatar.json").is_file());
    // A file where the folder belongs is not a folder of a build.
    let file = parent.join("file");
    std::fs::write(&file, b"x").unwrap();
    assert_eq!(refused(&built, &file), Some("out_not_empty"));
}

#[test]
fn a_face_too_large_for_a_package_is_refused_before_any_frame_is_read() {
    let png = source().encode().unwrap();
    let mut read = |id: &str| Err(Error::MissingFrame(id.to_owned()));
    // Lips of 300 pixels: the nine drawings would make an atlas wider than a package's pictures.
    let mut finder = common::Fixed(VecDeque::from([Some(moved(2.5, 0.0))]));
    let failed = build(
        &mut finder,
        Inputs {
            source: &png,
            frame: &mut read,
        },
        |_| (),
    );
    assert_eq!(failed.err().map(|e| e.kind()), Some("face_too_large"));
}

#[test]
fn a_frame_whose_lips_reach_past_the_morph_is_refused_naming_the_frame() {
    let set: HashMap<String, Vec<u8>> = frames().into_iter().collect();
    let png = source().encode().unwrap();
    let mut read = |id: &str| Ok(set[id].clone());
    let mut finder = common::finder();
    // The third landmark set is the A drawing's: its lips far wider than the mouth's morph.
    finder.0[2] = Some(common::landmarks(common::Mouth {
        half_width: 150.0,
        opening: 26.0,
        lip: 8.0,
    }));
    let failed = build(
        &mut finder,
        Inputs {
            source: &png,
            frame: &mut read,
        },
        |_| (),
    );
    assert!(matches!(failed, Err(Error::LipsOutside(id)) if id == "A"));
}

#[test]
fn a_frame_that_is_missing_or_not_the_size_of_the_source_stops_the_build() {
    let mut set: HashMap<String, Vec<u8>> = frames().into_iter().collect();
    let source = source().encode().unwrap();
    let removed = set.remove("blink").unwrap();
    assert!(matches!(run(set.clone(), &source), Err(Error::MissingFrame(id)) if id == "blink"));
    let small = soyeht_avatar_build::Picture::new(320, 320)
        .encode()
        .unwrap();
    set.insert("blink".to_owned(), small);
    assert!(matches!(run(set.clone(), &source), Err(Error::FrameSize(id)) if id == "blink"));
    set.insert("blink".to_owned(), removed);
    assert!(run(set, &source).is_ok());
}

/// The kind of the error a build of the made-up face ends with when the finder gives `first` for
/// the source picture and nothing for what comes after.
fn failure_kind(first: Option<Landmarks>) -> Option<&'static str> {
    let set: HashMap<String, Vec<u8>> = frames().into_iter().collect();
    let png = source().encode().unwrap();
    let mut read = |id: &str| Ok(set[id].clone());
    let mut finder = common::Fixed(VecDeque::from([first]));
    let inputs = Inputs {
        source: &png,
        frame: &mut read,
    };
    build(&mut finder, inputs, |_| ()).err().map(|e| e.kind())
}

/// The landmarks of the made-up face moved and scaled about its centre.
fn moved(scale: f64, down: f64) -> Landmarks {
    let mut face = common::landmarks(common::MOUTHS[0]);
    for p in &mut face.points {
        *p = [
            320.0 + (p[0] - 320.0) * scale,
            330.0 + (p[1] - 330.0) * scale + down,
        ];
    }
    face
}

#[test]
fn no_face_and_a_face_too_small_or_too_near_an_edge_are_named() {
    assert_eq!(failure_kind(None), Some("no_face"));
    // The same face at a tenth of the size (lips of 12 pixels), and with the mouth against the lower edge.
    assert_eq!(failure_kind(Some(moved(0.1, 0.0))), Some("face_too_small"));
    assert_eq!(
        failure_kind(Some(moved(1.0, 160.0))),
        Some("face_near_edge")
    );
}

#[test]
fn what_the_build_made_has_the_kinds_the_loader_names() {
    // A package whose atlas is not the size its cells say fails the loader with `atlas`: the
    // check of `Built` is the loader's, not a copy of it.
    let (mut built, _) = made_up();
    built.package.mouth.atlas.columns = 0;
    match built.check() {
        Err(Error::Package(error)) => assert_eq!(error.kind, ErrorKind::Atlas),
        other => panic!("{:?}", other.err().map(|e| e.kind())),
    }
}
