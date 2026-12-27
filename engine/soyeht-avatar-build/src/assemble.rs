//! The package from what the build found: the base picture, the atlas of the nine mouth
//! drawings, the eight eye patches, the mouth model and the warp, with every file as bytes and
//! the document that names them. The package passes the loader of `soyeht-avatar` before the
//! build says it is done (`Built::check`).

use crate::composite::Composited;
use crate::error::{Error, Result};
use crate::geometry::{Ellipse, Geometry};
use crate::models::hex_digest;
use crate::mouth_mesh::{Lips, parts};
use crate::picture::Picture;
use serde::Serialize;
use soyeht_avatar::{
    ActingTune, AssetInfo, Atlas, EYE_IDS, FORMAT, FileDecl, MAX_DOCUMENT_BYTES, MouthModel,
    Package, Patch, Size, VERSION, png_size,
};
use soyeht_platform::fs::{WriteMode, read_regular_under, write_atomic};
use std::{fs, path::Path};

/// The atlas has the nine drawings in a grid this many columns wide.
const ATLAS_COLUMNS: u32 = 3;
const ATLAS_ROWS: u32 = 3;
/// An eye patch is the changed box grown by this much, so a feathered edge is inside it.
const PATCH_MARGIN: u32 = 2;

/// The file of the document in a package folder.
pub use soyeht_avatar::DOCUMENT;

/// A package ready to be written: the document and the pictures it lists, each as the bytes of
/// its file, with the path it has inside the folder.
pub struct Built {
    pub package: Package,
    pub files: Vec<(String, Vec<u8>)>,
    /// What each frame needed to become the source plus its own change: how far it was moved to
    /// line up, and how many pixels of it differ from the source.
    pub frames: Vec<FrameReport>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FrameReport {
    pub id: String,
    pub shift: [f64; 2],
    #[serde(rename = "changedPixels")]
    pub changed_pixels: u32,
}

impl Built {
    /// The document as the bytes of `avatar.json`.
    pub fn document(&self) -> Result<Vec<u8>> {
        #[derive(Serialize)]
        struct Document<'a>(&'a Package);
        serde_json::to_vec(&Document(&self.package))
            .map_err(|_| Error::Io(std::io::ErrorKind::InvalidData))
    }

    /// What a loader knows of each picture of the package: its path, its bytes and its size.
    pub fn assets(&self) -> Vec<AssetInfo> {
        self.files
            .iter()
            .map(|(path, bytes)| AssetInfo {
                path: path.clone(),
                bytes: bytes.len() as u64,
                size: png_size(bytes),
            })
            .collect()
    }

    /// Every file of the package, the document `avatar.json` among them, in the order of their
    /// paths: the path, the size in bytes and the SHA-256 of the file.
    pub fn listing(&self) -> Result<Vec<(String, u64, String)>> {
        let document = self.document()?;
        let mut lines: Vec<(String, u64, String)> = self
            .files
            .iter()
            .map(|(path, bytes)| (path.clone(), bytes.len() as u64, hex_digest(bytes)))
            .collect();
        lines.push((
            DOCUMENT.to_owned(),
            document.len() as u64,
            hex_digest(&document),
        ));
        lines.sort();
        Ok(lines)
    }

    /// The hash of the package: the SHA-256 of the lines `path`, then the SHA-256 of the file, of
    /// every file of the listing. It changes when any byte of any file does.
    pub fn hash(&self) -> Result<String> {
        let listing = self.listing()?;
        Ok(soyeht_avatar::package_hash(
            listing
                .iter()
                .map(|(path, _, sha256)| (path.as_str(), sha256.as_str())),
        ))
    }

    /// Writes the package into `folder`, which becomes the package in one step: the files are
    /// written (the pictures first and the document last) into a folder beside it, which then
    /// takes its place. A `folder` that is there must be empty or be what an earlier build made
    /// (a document of this format and only the files such a build writes): a person's own folder
    /// is never written into, and never emptied.
    pub fn write(&self, folder: &Path) -> Result<()> {
        check_out(folder)?;
        let name = folder
            .file_name()
            .map_or_else(|| "package".into(), |n| n.to_string_lossy().into_owned());
        let beside = folder
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let temporary = beside.join(format!(".{name}.building-{}", std::process::id()));
        let aside = beside.join(format!(".{name}.building-{}-old", std::process::id()));
        // The folders above the package are made too, as a build into a new place has always done.
        fs::create_dir_all(beside)?;
        remove_leftovers(beside, &name, &[&temporary, &aside])?;
        fs::create_dir_all(&temporary)?;
        let written = self
            .write_files(&temporary)
            .and_then(|()| swap(&temporary, folder, &aside));
        // A cleanup that fails is logged and never takes the place of the error that is returned.
        if written.is_err()
            && temporary.exists()
            && let Err(error) = fs::remove_dir_all(&temporary)
        {
            soyeht_platform::log::failure("avatar.build_cleanup_failed", &error);
        }
        written
    }

    fn write_files(&self, folder: &Path) -> Result<()> {
        for (path, bytes) in &self.files {
            let target = folder.join(path);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            write_atomic(&target, bytes, WriteMode::KeepPermissions)?;
        }
        write_atomic(
            &folder.join(DOCUMENT),
            &self.document()?,
            WriteMode::KeepPermissions,
        )?;
        Ok(())
    }

    /// Loads the package the way a client does: the document against the sizes of the files. The
    /// build fails rather than write a package no renderer would accept.
    pub fn check(&self) -> Result<()> {
        let assets = self.assets();
        let document = self.document()?;
        let text = String::from_utf8(document)
            .map_err(|_| Error::Picture("a document that is not text"))?;
        Package::load(&text, &assets)
            .map(|_| ())
            .map_err(Error::Package)
    }
}

/// The box of the pixels that differ between two pictures of the same size, or `None` when they
/// are the same: `x, y, width, height`.
fn changed_box(a: &Picture, b: &Picture) -> Option<[u32; 4]> {
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0u32, 0u32);
    for y in 0..a.height {
        for x in 0..a.width {
            if a.pixel(x, y) != b.pixel(x, y) {
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x);
                y1 = y1.max(y);
            }
        }
    }
    (x1 >= x0 && y1 >= y0).then(|| [x0, y0, x1 - x0 + 1, y1 - y0 + 1])
}

/// The patch of an eye frame: the box in which it differs from the base, a little larger. A frame
/// that does not differ at all (a model that gave back the picture) is a patch of the place the
/// eyes are, so the package still lists all eight.
fn eye_patch(base: &Picture, frame: &Picture, eyes: &[Ellipse; 2]) -> Result<([u32; 4], Picture)> {
    let [x, y, w, h] = changed_box(base, frame).unwrap_or_else(|| {
        let left = eyes
            .iter()
            .map(|e| e.cx - e.rx)
            .fold(f64::INFINITY, f64::min);
        let top = eyes
            .iter()
            .map(|e| e.cy - e.ry)
            .fold(f64::INFINITY, f64::min);
        let right = eyes
            .iter()
            .map(|e| e.cx + e.rx)
            .fold(f64::NEG_INFINITY, f64::max);
        let bottom = eyes
            .iter()
            .map(|e| e.cy + e.ry)
            .fold(f64::NEG_INFINITY, f64::max);
        [
            left as u32,
            top as u32,
            (right - left) as u32,
            (bottom - top) as u32,
        ]
    });
    let x0 = x.saturating_sub(PATCH_MARGIN);
    let y0 = y.saturating_sub(PATCH_MARGIN);
    let x1 = (x + w + PATCH_MARGIN).min(base.width);
    let y1 = (y + h + PATCH_MARGIN).min(base.height);
    let rect = [x0, y0, x1.saturating_sub(x0), y1.saturating_sub(y0)];
    Ok((rect, frame.crop(rect)?))
}

/// The atlas: the crop of each of the nine drawings, side by side in the order of the shapes.
fn atlas(drawings: &[&Picture], crop: [u32; 4]) -> Result<Picture> {
    let [x, y, w, h] = crop;
    let mut out = Picture::new(w * ATLAS_COLUMNS, h * ATLAS_ROWS);
    for (i, drawing) in drawings.iter().enumerate() {
        let cell = drawing.crop([x, y, w, h])?;
        let (ox, oy) = (
            (i as u32 % ATLAS_COLUMNS) * w,
            (i as u32 / ATLAS_COLUMNS) * h,
        );
        for row in 0..h {
            for col in 0..w {
                out.set_pixel(ox + col, oy + row, cell.pixel(col, row));
            }
        }
    }
    Ok(out)
}

/// What the build knows when it assembles.
pub(crate) struct Parts<'a> {
    pub source: &'a Picture,
    pub geometry: &'a Geometry,
    /// The nine mouth drawings, `rest` first (the source itself), and the lip contours found in each.
    pub mouth: Vec<(&'a Picture, Lips)>,
    /// The eight eye frames by id.
    pub eyes: Vec<(&'static str, &'a Composited)>,
    pub frames: Vec<FrameReport>,
}

pub(crate) fn assemble(parts_in: &Parts<'_>) -> Result<Built> {
    let source = parts_in.source;
    let geometry = parts_in.geometry;
    let [bx, by, bw, bh] = geometry.mouth_box();
    geometry.mouth_box_inside(source.width, source.height)?;
    let crop = [bx as u32, by as u32, bw as u32, bh as u32];
    let drawings: Vec<&Picture> = parts_in.mouth.iter().map(|(p, _)| *p).collect();
    let lips: Vec<Lips> = parts_in.mouth.iter().map(|(_, l)| l.clone()).collect();
    let mesh = parts(&lips, geometry.boundary(), [bx, by, bw, bh])?;
    let atlas_picture = atlas(&drawings, crop)?;
    let mut files = vec![
        ("base.png".to_owned(), source.encode()?),
        ("mouth_atlas.png".to_owned(), atlas_picture.encode()?),
    ];
    let mut decls = vec![
        FileDecl {
            path: "base.png".into(),
            width: source.width,
            height: source.height,
        },
        FileDecl {
            path: "mouth_atlas.png".into(),
            width: atlas_picture.width,
            height: atlas_picture.height,
        },
    ];
    let mut patches = Vec::new();
    let ellipses = geometry.eye_ellipses();
    for id in EYE_IDS {
        let Some((_, frame)) = parts_in.eyes.iter().find(|(name, _)| *name == id) else {
            return Err(Error::MissingFrame(id.to_owned()));
        };
        let (rect, picture) = eye_patch(source, &frame.picture, &ellipses)?;
        let path = format!("eyes/{id}.png");
        files.push((path.clone(), picture.encode()?));
        decls.push(FileDecl {
            path: path.clone(),
            width: rect[2],
            height: rect[3],
        });
        patches.push(Patch {
            id: id.to_owned(),
            file: path,
            rect,
        });
    }
    let package = Package {
        format: FORMAT.to_owned(),
        version: VERSION.to_owned(),
        canvas: Size {
            width: source.width,
            height: source.height,
        },
        files: decls,
        base: "base.png".to_owned(),
        mouth: MouthModel {
            atlas: Atlas {
                file: "mouth_atlas.png".to_owned(),
                columns: ATLAS_COLUMNS,
                rows: ATLAS_ROWS,
            },
            parts: mesh,
        },
        eyes: patches,
        warp: geometry.warp((source.width, source.height)),
        acting: ActingTune::default(),
    };
    let built = Built {
        package,
        files,
        frames: parts_in.frames.clone(),
    };
    built.check()?;
    Ok(built)
}

/// Refuses a folder a build must not write into: one that is not empty and is not what an earlier
/// build made. A caller that builds for a long time asks first, so a wrong folder costs nothing.
pub fn check_out(folder: &Path) -> Result<()> {
    if folder.exists() && !is_empty_or_an_earlier_build(folder)? {
        return Err(Error::OutNotEmpty);
    }
    Ok(())
}

/// How old the folder a killed build left must be before the next build removes it: a build that
/// runs takes seconds to minutes, so an hour is a build that does not run any more.
const STALE_AFTER: std::time::Duration = std::time::Duration::from_secs(3600);

/// Removes this build's own two folders if they are there, and the `.{name}.building-*` folders of
/// builds that were killed (older than [`STALE_AFTER`]): they would pile up beside the package.
fn remove_leftovers(beside: &Path, name: &str, own: &[&Path]) -> Result<()> {
    for leftover in own {
        if leftover.exists() {
            fs::remove_dir_all(leftover)?;
        }
    }
    let prefix = format!(".{name}.building-");
    for entry in fs::read_dir(beside)?.flatten() {
        let old = entry
            .metadata()
            .and_then(|metadata| metadata.modified())
            .is_ok_and(|modified| modified.elapsed().is_ok_and(|age| age > STALE_AFTER));
        let name = entry.file_name().to_string_lossy().into_owned();
        // The `-old` of a swap that is under way keeps the old package's time: while the folder that
        // is being swapped in (its twin) is there, the build is running.
        let aside_of_a_running_build = name
            .strip_suffix("-old")
            .is_some_and(|twin| beside.join(twin).exists());
        if old
            && name.starts_with(&prefix)
            && !aside_of_a_running_build
            && let Err(error) = fs::remove_dir_all(entry.path())
        {
            soyeht_platform::log::failure("avatar.build_cleanup_failed", &error);
        }
    }
    Ok(())
}

/// Puts the finished folder where `folder` is. What was there goes aside first and is removed only
/// once the new one is in place, so a rename that fails leaves the old package as it was.
fn swap(finished: &Path, folder: &Path, aside: &Path) -> Result<()> {
    if !folder.exists() {
        return Ok(fs::rename(finished, folder)?);
    }
    fs::rename(folder, aside)?;
    if let Err(error) = fs::rename(finished, folder) {
        // Put the old one back; if even that fails, the old package is in `aside` and the person
        // is told by the failure the rename gave.
        if let Err(restore) = fs::rename(aside, folder) {
            soyeht_platform::log::failure("avatar.build_restore_failed", &restore);
        }
        return Err(error.into());
    }
    if let Err(error) = fs::remove_dir_all(aside) {
        soyeht_platform::log::failure("avatar.build_cleanup_failed", &error);
    }
    Ok(())
}

/// Whether `folder` is empty or holds only what an earlier build wrote: `avatar.json` of this format,
/// `base.png`, `mouth_atlas.png` and PNGs in `eyes`.
fn is_empty_or_an_earlier_build(folder: &Path) -> Result<bool> {
    if !folder.is_dir() {
        return Ok(false);
    }
    let mut entries = fs::read_dir(folder)?.collect::<std::io::Result<Vec<_>>>()?;
    if entries.is_empty() {
        return Ok(true);
    }
    // Each name is what a build writes: the pictures and the document are regular files and `eyes` is a
    // folder, no link, so a folder of the person's own that has one of these names is not removed.
    let known = |entry: &fs::DirEntry| {
        let Ok(kind) = entry.file_type() else {
            return false;
        };
        match entry.file_name().to_string_lossy().as_ref() {
            "avatar.json" | "base.png" | "mouth_atlas.png" => kind.is_file(),
            "eyes" => kind.is_dir(),
            _ => false,
        }
    };
    if !entries.iter().all(known) {
        return Ok(false);
    }
    // A stranger's `avatar.json` is read bounded: what is not a regular file of a document's size is
    // not an earlier build's.
    let Ok(document) = read_regular_under(folder, Path::new(DOCUMENT), MAX_DOCUMENT_BYTES as u64)
    else {
        return Ok(false);
    };
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(&document) else {
        return Ok(false);
    };
    if value["format"] != FORMAT {
        return Ok(false);
    }
    entries.retain(|entry| entry.file_name() == "eyes");
    for eyes in entries {
        let only_pictures = eyes.path().is_dir()
            && fs::read_dir(eyes.path())?.all(|file| {
                file.is_ok_and(|file| file.file_name().to_string_lossy().ends_with(".png"))
            });
        if !only_pictures {
            return Ok(false);
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_swap_that_fails_leaves_the_package_that_was_there_and_one_that_works_replaces_it() {
        let parent = soyeht_platform::testing::scratch_dir("avatar-build-swap");
        let (folder, aside) = (parent.join("package"), parent.join(".package.old"));
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("avatar.json"), b"old").unwrap();
        // The new folder is not there, so the rename that would put it in place fails.
        assert!(swap(&parent.join("missing"), &folder, &aside).is_err());
        assert_eq!(fs::read(folder.join("avatar.json")).unwrap(), b"old");
        assert!(!aside.exists());
        let finished = parent.join("finished");
        fs::create_dir(&finished).unwrap();
        fs::write(finished.join("avatar.json"), b"new").unwrap();
        swap(&finished, &folder, &aside).unwrap();
        assert_eq!(fs::read(folder.join("avatar.json")).unwrap(), b"new");
        assert!(!aside.exists() && !finished.exists());
    }

    #[test]
    fn a_folder_of_a_stranger_with_a_document_too_large_to_be_one_is_not_an_earlier_build() {
        let folder = soyeht_platform::testing::scratch_dir("avatar-build-stranger");
        fs::write(
            folder.join("avatar.json"),
            vec![b' '; MAX_DOCUMENT_BYTES + 1],
        )
        .unwrap();
        assert!(!is_empty_or_an_earlier_build(&folder).unwrap());
        assert!(matches!(check_out(&folder), Err(Error::OutNotEmpty)));
    }

    #[test]
    fn a_folder_of_the_person_that_is_named_like_a_picture_of_a_build_is_not_removed() {
        let folder = soyeht_platform::testing::scratch_dir("avatar-build-named");
        fs::write(
            folder.join("avatar.json"),
            format!("{{\"format\":\"{FORMAT}\"}}"),
        )
        .unwrap();
        assert!(is_empty_or_an_earlier_build(&folder).unwrap());
        fs::create_dir(folder.join("base.png")).unwrap();
        assert!(!is_empty_or_an_earlier_build(&folder).unwrap());
    }

    /// The folder open in a way that lets its time be set, which Windows does not do by default.
    fn opened_folder(folder: &Path) -> fs::File {
        let mut options = fs::OpenOptions::new();
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt as _;
            const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
            options.write(true).custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
        }
        #[cfg(not(windows))]
        options.read(true);
        options.open(folder).unwrap()
    }

    #[test]
    fn the_folders_of_killed_builds_are_removed_when_they_are_old_and_the_builds_own_always() {
        let beside = soyeht_platform::testing::scratch_dir("avatar-build-stale");
        let (own, old, fresh, other) = (
            beside.join(".package.building-1"),
            beside.join(".package.building-2"),
            beside.join(".package.building-3"),
            beside.join(".other.building-2"),
        );
        for folder in [&own, &old, &fresh, &other] {
            fs::create_dir(folder).unwrap();
        }
        let long_ago = std::time::SystemTime::now() - STALE_AFTER * 2;
        for folder in [&old, &other] {
            opened_folder(folder).set_modified(long_ago).unwrap();
        }
        remove_leftovers(&beside, "package", &[&own]).unwrap();
        assert!(!own.exists() && !old.exists());
        assert!(fresh.exists() && other.exists());
    }
}
