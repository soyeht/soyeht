use std::fmt;

/// A repository operation that leaves the folder in a state a commit cannot carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Rebase,
    Merge,
    CherryPick,
    Revert,
    Bisect,
}

/// Why a folder cannot be carried exactly. The engine turns each into the reason it tells the
/// person; the crate names none of them on the wire.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    NoRepository,
    /// The branch has no commit yet, so there is nothing to build the work on.
    NoCommits,
    DetachedHead,
    NoOrigin,
    GitBusy(Operation),
    Conflicts,
    /// The first folder that holds a repository of its own.
    NestedRepository(String),
    /// The first submodule with work that exists only here.
    SubmoduleUnpushed(String),
    LfsUnpushed,
    TooLarge {
        bytes: u64,
        limit: u64,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    Refused(Refusal),
    /// A path that cannot exist safely on this machine: the first such name, cut for display.
    UnsafePath(String),
    /// The commits the work builds on are not here and the target's origin does not have them.
    BaseMissing,
    /// A bundle for a repository that is here must build on commits that are here already.
    BuildsOnNothing,
    BundleInvalid,
    /// An identifier, a branch name or an object the sender wrote is not what it must be.
    ManifestInvalid,
    /// The worktree is not the clean checkout of the head the move expects.
    WorktreeNotClean,
    /// A branch of the move exists and is not where this move would put it.
    BranchChanged,
    /// What was written is not what the source captured.
    ApplyMismatch,
    Command(crate::Error),
    Io(std::io::ErrorKind),
}

pub type Result<T> = std::result::Result<T, Error>;

impl From<Refusal> for Error {
    fn from(refusal: Refusal) -> Self {
        Self::Refused(refusal)
    }
}

impl From<crate::Error> for Error {
    fn from(error: crate::Error) -> Self {
        Self::Command(error)
    }
}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error.kind())
    }
}

impl std::error::Error for Error {}

/// The kind of a failure and never what it carries: an unsafe path names a file.
impl soyeht_platform::log::Failure for Error {
    fn failure_kind(&self) -> String {
        match self {
            Self::Command(error) => format!("{error:?}"),
            Self::Io(kind) => format!("{kind:?}"),
            _ => "Refused".to_owned(),
        }
    }
}

impl Error {
    fn message(&self) -> &'static str {
        match self {
            Self::Refused(_) => "the folder cannot be carried exactly",
            Self::UnsafePath(_) => "a path cannot exist safely on this machine",
            Self::BaseMissing => "the commits the work builds on are not available here",
            Self::BuildsOnNothing => "the bundle does not build on a commit this repository has",
            Self::BundleInvalid => "the bundle is not what the move allows",
            Self::ManifestInvalid => "the move's description is not valid",
            Self::WorktreeNotClean => "the worktree is not a clean checkout of the head",
            Self::BranchChanged => "a branch of the move is not where the move would put it",
            Self::ApplyMismatch => "the written files are not what the source captured",
            Self::Command(_) => "git did not do what the move asked",
            Self::Io(_) => "a file of the move could not be read or written",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Command(error) => error.fmt(out),
            other => out.write_str(other.message()),
        }
    }
}
