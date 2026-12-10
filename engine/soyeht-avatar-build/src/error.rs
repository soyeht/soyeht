//! What can go wrong while an avatar is built. Every variant names a cause the person or the
//! agent can act on and carries no path and no text a system gave: the label of `kind` is what a
//! log line and the engine's build state keep (ADR 0166, slice 9b).

use std::{fmt, io};

/// The id `NoFace` carries for the source picture, which is no frame.
pub(crate) const SOURCE_PICTURE: &str = "the source picture";

#[derive(Debug)]
pub enum Error {
    /// A file could not be read or written: its kind only, since the system's message can name a
    /// path.
    Io(io::ErrorKind),
    /// A picture that cannot be used: the reason is a fixed phrase.
    Picture(&'static str),
    /// The folder has no picture for this frame.
    MissingFrame(String),
    /// A frame is not the size of the source picture.
    FrameSize(String),
    /// No face was found in this picture (`source` for the source picture).
    NoFace(String),
    /// The face is too small in the picture for a mouth to be drawn on it.
    FaceTooSmall,
    /// The face is so large that the mouth's pictures would pass what a package may hold.
    FaceTooLarge,
    /// The lips of this frame reach past the edge of the mouth's morph: opened wider than the
    /// rest of the mouth lets the mesh hold.
    LipsOutside(String),
    /// The output folder holds something that a build did not make.
    OutNotEmpty,
    /// A frame's file could not be read (its id).
    FrameUnreadable(String),
    /// The mouth or an eye lies so near an edge that the picture cannot hold what is drawn there.
    FaceNearEdge,
    /// A model the build needs is not installed.
    ModelMissing(&'static str),
    /// A model file is not the one that was pinned.
    ModelChecksum(&'static str),
    /// The model host could not be reached, or sent something else than the file.
    ModelDownload(&'static str),
    /// The model runtime refused a model or an input, or would not load: a fixed phrase.
    Runtime(&'static str),
    /// No model runtime is pinned for this system: the build cannot run here.
    Unsupported(&'static str),
    /// The package the build made does not pass the load rules of the format.
    Package(soyeht_avatar::PackageError),
}

/// Every kind an error can have, which the engine that starts a build reads (contract 19 section
/// 7); a test keeps them equal to the labels of `Error::kind`.
pub const KINDS: [&str; 16] = [
    "io",
    "picture",
    "missing_frame",
    "frame_size",
    "no_face",
    "face_too_small",
    "face_too_large",
    "lips_outside",
    "out_not_empty",
    "face_near_edge",
    "model_missing",
    "model_checksum",
    "model_download",
    "runtime",
    "unsupported",
    "package",
];

impl Error {
    /// A stable label, the same in every language and with no value in it.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Io(_) => "io",
            Self::Picture(_) => "picture",
            Self::MissingFrame(_) => "missing_frame",
            Self::FrameSize(_) => "frame_size",
            Self::NoFace(_) => "no_face",
            Self::FaceTooSmall => "face_too_small",
            Self::FaceTooLarge => "face_too_large",
            Self::LipsOutside(_) => "lips_outside",
            Self::OutNotEmpty => "out_not_empty",
            Self::FrameUnreadable(_) => "io",
            Self::FaceNearEdge => "face_near_edge",
            Self::ModelMissing(_) => "model_missing",
            Self::ModelChecksum(_) => "model_checksum",
            Self::ModelDownload(_) => "model_download",
            Self::Runtime(_) => "runtime",
            Self::Unsupported(_) => "unsupported",
            Self::Package(_) => "package",
        }
    }
}

impl Error {
    /// The id of the frame this error is about, when it is about one: what the engine makes again
    /// when a new picture can fix it (contract 19 section 10). A picture of the source is not a frame.
    pub fn frame(&self) -> Option<&str> {
        match self {
            Self::MissingFrame(id)
            | Self::FrameSize(id)
            | Self::LipsOutside(id)
            | Self::FrameUnreadable(id) => Some(id),
            Self::NoFace(id) if id != SOURCE_PICTURE => Some(id),
            _ => None,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(kind) => write!(f, "A file could not be read or written: {kind}"),
            Self::Picture(reason) => write!(f, "A picture cannot be used: {reason}"),
            Self::MissingFrame(id) => write!(f, "The folder has no picture for the frame {id}"),
            Self::FrameSize(id) => {
                write!(f, "The frame {id} is not the size of the source picture")
            }
            Self::NoFace(frame) => write!(f, "No face was found in {frame}"),
            Self::FaceTooSmall => f.write_str(
                "The face is too small in the picture: its lips are under 40 pixels wide. Use a picture where the face is larger",
            ),
            Self::FaceTooLarge => f.write_str(
                "The face is too large in the picture: the mouth's pictures would pass what an avatar package may hold. Use a picture with room around the face",
            ),
            Self::LipsOutside(id) => write!(
                f,
                "In the frame {id} the lips reach past the edge of the mouth's morph: the mouth is opened wider than the mesh can hold; make the frame again with a smaller opening"
            ),
            Self::OutNotEmpty => f.write_str(
                "The output folder is not empty and is not the package of an earlier build: give another folder",
            ),
            Self::FrameUnreadable(id) => {
                write!(f, "The picture for the frame {id} could not be read")
            }
            Self::FaceNearEdge => f.write_str(
                "The face is too near an edge of the picture: leave room around it",
            ),
            Self::ModelMissing(id) => write!(
                f,
                "The face model {id} is not installed: run `soyeht avatar models install`"
            ),
            Self::ModelChecksum(id) => write!(f, "The face model {id} is not the file that was pinned"),
            Self::ModelDownload(reason) => write!(f, "The face models could not be downloaded: {reason}"),
            Self::Runtime(reason) => write!(f, "The model runtime failed: {reason}"),
            Self::Unsupported(reason) => write!(f, "This system cannot build an avatar: {reason}"),
            Self::Package(error) => write!(
                f,
                "The package the build made fails the load rules ({} at {})",
                error.kind.as_str(),
                error.at
            ),
        }
    }
}

impl From<io::Error> for Error {
    fn from(source: io::Error) -> Self {
        Self::Io(source.kind())
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kinds_are_the_labels_of_every_variant_once() {
        let every = [
            Error::Io(io::ErrorKind::NotFound),
            Error::Picture("x"),
            Error::MissingFrame(String::new()),
            Error::FrameSize(String::new()),
            Error::NoFace(String::new()),
            Error::FaceTooSmall,
            Error::FaceTooLarge,
            Error::LipsOutside(String::new()),
            Error::OutNotEmpty,
            Error::FrameUnreadable(String::new()),
            Error::FaceNearEdge,
            Error::ModelMissing("x"),
            Error::ModelChecksum("x"),
            Error::ModelDownload("x"),
            Error::Runtime("x"),
            Error::Unsupported("x"),
            Error::Package(soyeht_avatar::PackageError {
                kind: soyeht_avatar::ErrorKind::Atlas,
                at: String::new(),
            }),
        ];
        let labels: std::collections::BTreeSet<&str> = every.iter().map(Error::kind).collect();
        let kinds: std::collections::BTreeSet<&str> = KINDS.into_iter().collect();
        assert_eq!(labels, kinds);
        assert_eq!(kinds.len(), KINDS.len(), "a kind listed twice");
    }

    #[test]
    fn an_error_names_the_frame_it_is_about_and_the_source_picture_is_none() {
        assert_eq!(Error::LipsOutside("A".into()).frame(), Some("A"));
        assert_eq!(Error::FrameSize("blink".into()).frame(), Some("blink"));
        assert_eq!(Error::NoFace("O".into()).frame(), Some("O"));
        assert_eq!(Error::NoFace(SOURCE_PICTURE.into()).frame(), None);
        assert_eq!(Error::FaceTooSmall.frame(), None);
        assert_eq!(Error::Io(io::ErrorKind::NotFound).frame(), None);
    }
}
