//! What can go wrong while an avatar is built. Every variant names a cause the person or the
//! agent can act on and carries no path and no text a system gave: the label of `kind` is what a
//! log line and the engine's build state keep (ADR 0166, slice 9b).

use soyeht_protocol::avatar_build;
use std::{fmt, io};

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

impl Error {
    /// A stable label, the same in every language and with no value in it.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Io(_) => avatar_build::FAILURE_IO,
            Self::Picture(_) => avatar_build::FAILURE_PICTURE,
            Self::MissingFrame(_) => avatar_build::FAILURE_MISSING_FRAME,
            Self::FrameSize(_) => avatar_build::FAILURE_FRAME_SIZE,
            Self::NoFace(_) => avatar_build::FAILURE_NO_FACE,
            Self::FaceTooSmall => avatar_build::FAILURE_FACE_TOO_SMALL,
            Self::FaceTooLarge => avatar_build::FAILURE_FACE_TOO_LARGE,
            Self::LipsOutside(_) => avatar_build::FAILURE_LIPS_OUTSIDE,
            Self::OutNotEmpty => avatar_build::FAILURE_OUT_NOT_EMPTY,
            Self::FrameUnreadable(_) => avatar_build::FAILURE_IO,
            Self::FaceNearEdge => avatar_build::FAILURE_FACE_NEAR_EDGE,
            Self::ModelMissing(_) => avatar_build::FAILURE_MODEL_MISSING,
            Self::ModelChecksum(_) => avatar_build::FAILURE_MODEL_CHECKSUM,
            Self::ModelDownload(_) => avatar_build::FAILURE_MODEL_DOWNLOAD,
            Self::Runtime(_) => avatar_build::FAILURE_RUNTIME,
            Self::Unsupported(_) => avatar_build::FAILURE_UNSUPPORTED,
            Self::Package(_) => avatar_build::FAILURE_PACKAGE,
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
        // The kinds the program reports are the contract's list (`x-avatarBuild`), each once.
        let listed: std::collections::BTreeSet<&str> =
            soyeht_protocol::avatar_build::PROGRAM_FAILURES
                .into_iter()
                .collect();
        assert_eq!(labels, listed);
    }
}
