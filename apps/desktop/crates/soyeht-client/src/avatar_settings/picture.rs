//! The source picture of an avatar, ready for `avatar.create`: a PNG within the engine's limits
//! (contract 19 section 2), and the small copy of it this device keeps to draw the picker.

use crate::attachments::image_prep::{decode, encode_png, scaled};
use image::{ImageDecoder, ImageReader, imageops::FilterType, metadata::Orientation};
use soyeht_protocol::limits;
use std::path::{Path, PathBuf};

/// A file larger than this is not read: a picture of a face never needs it, and a PNG that fits the
/// engine's limit is a fraction of it.
pub const FILE_LIMIT_BYTES: usize = 4 * limits::AVATAR_PICTURE_BYTES;

/// The longest side of the copy this device keeps, in pixels: enough for the picker at any density.
const FACE_SIDE: u32 = 256;

/// The folder of those copies in the profile's data directory.
const FACES: &str = "avatar-pictures";

/// How many times a picture that is still too large is made smaller.
const SHRINKS: usize = 8;

/// Why a picture cannot become an avatar's source picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PictureFailure {
    /// The file is larger than the client reads at all.
    FileTooLarge,
    /// The bytes are not a picture this app can read.
    Unreadable,
    /// The picture could not be written as a PNG small enough for the engine.
    TooLarge,
}

impl PictureFailure {
    pub fn message(self) -> &'static str {
        match self {
            Self::FileTooLarge => "That file is too large to be a picture of a face.",
            Self::Unreadable => "That file is not a picture Soyeht can read.",
            Self::TooLarge => "That picture is too large, even after Soyeht made it smaller.",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvatarPicture {
    pub png: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

impl AvatarPicture {
    /// The picture in `data` as an avatar's source picture. A PNG the engine accepts is kept as it
    /// is. Any other picture this app reads (JPEG, a larger PNG) is turned the right way up, shrunk
    /// to the dimension limit and written as a PNG, and shrunk further, a step at a time, until it
    /// fits the byte limit.
    pub fn prepare(data: &[u8]) -> Result<Self, PictureFailure> {
        if data.len() > FILE_LIMIT_BYTES {
            return Err(PictureFailure::FileTooLarge);
        }
        let image = decode(data).ok_or(PictureFailure::Unreadable)?;
        if let Some((width, height)) = accepted_png_size(data)
            && is_upright(data)
        {
            return Ok(Self {
                png: data.to_vec(),
                width,
                height,
            });
        }
        let mut longest = u32::try_from(limits::AVATAR_PICTURE_DIMENSION).unwrap_or(u32::MAX);
        for _ in 0..SHRINKS {
            let shrunk = scaled(&image, longest, FilterType::Lanczos3);
            let png = encode_png(&shrunk).ok_or(PictureFailure::Unreadable)?;
            if png.len() <= limits::AVATAR_PICTURE_BYTES {
                return Ok(Self {
                    png,
                    width: shrunk.width(),
                    height: shrunk.height(),
                });
            }
            let side = shrunk.width().max(shrunk.height()).min(longest);
            longest = (side * 4 / 5).max(1);
        }
        Err(PictureFailure::TooLarge)
    }

    /// A small PNG of the picture for the picker of this device.
    pub fn face(&self) -> Option<Vec<u8>> {
        let image = decode(&self.png)?;
        encode_png(&scaled(&image, FACE_SIDE, FilterType::Triangle))
    }
}

/// Whether the picture carries no EXIF orientation that turns it.
fn is_upright(data: &[u8]) -> bool {
    let Ok(reader) = ImageReader::new(std::io::Cursor::new(data)).with_guessed_format() else {
        return false;
    };
    let Ok(mut decoder) = reader.into_decoder() else {
        return false;
    };
    matches!(decoder.orientation(), Ok(Orientation::NoTransforms))
}

/// The PNG header's size when `data` is a PNG the engine accepts as it is: the signature, then the
/// `IHDR` chunk, declaring neither a width nor a height of zero or over the dimension limit, in at
/// most the byte limit. The engine reads the header and nothing more.
fn accepted_png_size(data: &[u8]) -> Option<(u32, u32)> {
    const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    if data.len() < 24 || data.len() > limits::AVATAR_PICTURE_BYTES {
        return None;
    }
    if data[..8] != SIGNATURE || &data[12..16] != b"IHDR" {
        return None;
    }
    let value =
        |at: usize| u32::from_be_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]]);
    let (width, height) = (value(16), value(20));
    let limit = u32::try_from(limits::AVATAR_PICTURE_DIMENSION).unwrap_or(u32::MAX);
    ((1..=limit).contains(&width) && (1..=limit).contains(&height)).then_some((width, height))
}

/// The letter an avatar stands for where it has no picture: the first of its name, in capitals.
pub fn initial(name: &str) -> String {
    name.chars()
        .next()
        .map_or_else(String::new, |first| first.to_uppercase().collect())
}

/// The file this device keeps the picture of `avatar_id` in, under `data_directory`. An id that is
/// not a plain name has none.
pub fn face_file(data_directory: &Path, avatar_id: &str) -> Option<PathBuf> {
    let plain = !avatar_id.is_empty()
        && avatar_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    plain.then(|| data_directory.join(FACES).join(format!("{avatar_id}.png")))
}

/// Keeps `png`, the small picture of an avatar, in this device's data directory.
pub(super) fn keep_face(avatar_id: &str, png: &[u8]) -> std::io::Result<()> {
    let data = crate::profile::data_directory_of_profile()
        .map_err(|error| std::io::Error::other(error.to_string()))?;
    let file = face_file(&data, avatar_id)
        .ok_or_else(|| std::io::Error::other("the avatar's id is not a plain name"))?;
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let partial = file.with_extension("png.part");
    std::fs::write(&partial, png)?;
    std::fs::rename(&partial, &file)
}
