//! What can go wrong while an avatar is built. Every variant names a cause the person or the
//! agent can act on and carries no path and no text a system gave: the label of `kind` is what a
//! log line and the engine's build state keep (ADR 0166, slice 9b).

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
    /// The mouth or an eye lies so near an edge that the picture cannot hold what is drawn there.
    FaceNearEdge,
    /// A model the build needs is not installed.
    ModelMissing(&'static str),
    /// A model file is not the one that was pinned.
    ModelChecksum(&'static str),
    /// The model host could not be reached, or sent something else than the file.
    ModelDownload(&'static str),
    /// The model runtime refused a model or an input: a fixed phrase.
    Runtime(&'static str),
    /// The package the build made does not pass the load rules of the format.
    Package(soyeht_avatar::PackageError),
}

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
            Self::FaceNearEdge => "face_near_edge",
            Self::ModelMissing(_) => "model_missing",
            Self::ModelChecksum(_) => "model_checksum",
            Self::ModelDownload(_) => "model_download",
            Self::Runtime(_) => "runtime",
            Self::Package(_) => "package",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(kind) => write!(formatter, "A file could not be read or written ({kind})"),
            Self::Picture(reason) => write!(formatter, "A picture cannot be used: {reason}"),
            Self::MissingFrame(id) => write!(formatter, "The folder has no picture for the frame {id}"),
            Self::FrameSize(id) => {
                write!(formatter, "The frame {id} is not the size of the source picture")
            }
            Self::NoFace(frame) => write!(formatter, "No face was found in {frame}"),
            Self::FaceTooSmall => formatter.write_str(
                "The face is too small in the picture: use one where it fills at least a third of the height",
            ),
            Self::FaceNearEdge => formatter.write_str(
                "The face is too near an edge of the picture: leave room around it",
            ),
            Self::ModelMissing(id) => write!(
                formatter,
                "The face model {id} is not installed: run `soyeht avatar models install`"
            ),
            Self::ModelChecksum(id) => write!(formatter, "The face model {id} is not the file that was pinned"),
            Self::ModelDownload(reason) => write!(formatter, "The face models could not be downloaded: {reason}"),
            Self::Runtime(reason) => write!(formatter, "The model runtime failed: {reason}"),
            Self::Package(error) => write!(
                formatter,
                "The package the build made fails the load rules ({} at {})",
                error.kind.as_str(),
                error.at
            ),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error.kind())
    }
}

pub type Result<T> = std::result::Result<T, Error>;
