//! What can go wrong between the person's choice and the picture that comes back. Every variant
//! names a cause the person or the agent can act on, and none carries a key or a path.

use std::{fmt, io, time::Duration};

#[derive(Debug)]
pub enum Error {
    /// The catalogue has no entry with this id.
    UnknownProvider(String),
    /// The frame spec has no frame with this id.
    UnknownFrame(String),
    /// The entry has no address and the person gave none.
    NeedsEndpoint,
    /// The entry names no model and the person gave none.
    NeedsModel,
    /// The person gave something the provider does not take (a model, a seed).
    NotUsed(&'static str),
    /// The address cannot be used: the reason is a fixed phrase.
    InvalidEndpoint(&'static str),
    /// The entry needs the person's own key and none is stored.
    MissingKey,
    /// Keys are stored for this provider, but none for this address.
    KeyForAnotherAddress,
    /// A key that cannot travel in a request header.
    InvalidKey(&'static str),
    /// A picture that cannot be used: the reason is a fixed phrase.
    Picture(&'static str),
    /// The picture is not a multiple of the size the entry needs.
    SourceSize {
        width: u32,
        height: u32,
        multiple: u32,
    },
    /// The service refused the key.
    Unauthorized,
    /// The service asked to slow down, for this long when it said so.
    RateLimited(Option<Duration>),
    /// The service answered with an error. `reason` is the short text it gave, when it gave one.
    Provider { status: u16, reason: Option<String> },
    /// The service could not be reached, or curl failed before an answer.
    Unreachable,
    /// The answer from the service was cut off before it finished.
    CutOff,
    /// The service answered with something this adapter does not understand.
    BadResponse(&'static str),
    /// The job did not finish in time.
    TimedOut,
    /// The server ran the job and reported an error.
    JobFailed,
    /// A request value that cannot be written into the request.
    InvalidRequest(&'static str),
    /// A catalogue or spec that does not read (a build defect, caught by the crate's tests).
    Data(&'static str),
    /// A file could not be read or written: its kind only, since the system's message can name a
    /// path.
    Io(io::ErrorKind),
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownProvider(id) => write!(formatter, "No image provider has the id {id}"),
            Self::UnknownFrame(id) => write!(formatter, "No frame has the id {id}"),
            Self::NeedsEndpoint => {
                formatter.write_str("This provider needs an address (--endpoint)")
            }
            Self::NeedsModel => formatter.write_str("This provider needs a model name (--model)"),
            Self::NotUsed(what) => write!(formatter, "This provider takes no {what}"),
            Self::InvalidEndpoint(reason) => {
                write!(formatter, "The address cannot be used: {reason}")
            }
            Self::MissingKey => formatter.write_str(
                "This provider needs your own key: store it with `soyeht avatar key set`",
            ),
            Self::KeyForAnotherAddress => formatter.write_str(
                "A key is stored for this provider, but not for this address: \
store it with `soyeht avatar key set PROVIDER --endpoint ADDRESS`",
            ),
            Self::InvalidKey(reason) => write!(formatter, "The key cannot be used: {reason}"),
            Self::Picture(reason) => write!(formatter, "The picture cannot be used: {reason}"),
            Self::SourceSize {
                width,
                height,
                multiple,
            } => write!(
                formatter,
                "The picture is {width}x{height}; this provider needs both sides to be a multiple of {multiple}"
            ),
            Self::Unauthorized => formatter.write_str("The service refused the key"),
            Self::RateLimited(_) => {
                formatter.write_str("The service asked to slow down; try again later")
            }
            Self::Provider {
                status,
                reason: Some(reason),
            } => write!(formatter, "The service answered {status}: {reason}"),
            Self::Provider {
                status,
                reason: None,
            } => write!(formatter, "The service answered {status}"),
            Self::Unreachable => formatter.write_str("The service could not be reached"),
            Self::CutOff => formatter
                .write_str("The service answered something unexpected: the answer was cut off"),
            Self::BadResponse(reason) => {
                write!(
                    formatter,
                    "The service answered something unexpected: {reason}"
                )
            }
            Self::TimedOut => formatter.write_str("The picture was not ready in time"),
            Self::JobFailed => {
                formatter.write_str("The server reported an error while it made the picture")
            }
            Self::InvalidRequest(reason) => {
                write!(formatter, "The request cannot be sent: {reason}")
            }
            Self::Data(reason) => write!(formatter, "The built-in data is broken: {reason}"),
            Self::Io(kind) => write!(formatter, "A file could not be read or written ({kind})"),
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

/// The words `Error::kind` gives, which contract 19 section 10 lists as failure kinds.
pub const KINDS: [&str; 9] = [
    "provider_unknown",
    "provider_settings",
    "provider_key",
    "picture_size",
    "picture",
    "provider_unreachable",
    "provider_failed",
    "timed_out",
    "io",
];

impl Error {
    /// The stable word for what a screen or the engine tells the person (contract 19 section 10): the
    /// provider is not one, its address or model or the picture's size is wrong, its key is missing or
    /// refused, it cannot be reached, it answered badly or took too long, or a file could not be used.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::UnknownProvider(_) => "provider_unknown",
            Self::NeedsEndpoint
            | Self::NeedsModel
            | Self::NotUsed(_)
            | Self::InvalidEndpoint(_)
            | Self::InvalidRequest(_) => "provider_settings",
            Self::MissingKey
            | Self::KeyForAnotherAddress
            | Self::InvalidKey(_)
            | Self::Unauthorized => "provider_key",
            Self::SourceSize { .. } => "picture_size",
            Self::Picture(_) => "picture",
            Self::Unreachable => "provider_unreachable",
            Self::RateLimited(_)
            | Self::Provider { .. }
            | Self::CutOff
            | Self::BadResponse(_)
            | Self::JobFailed => "provider_failed",
            Self::TimedOut => "timed_out",
            Self::UnknownFrame(_) | Self::Data(_) | Self::Io(_) => "io",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_error_says_a_kind_of_the_list_and_every_kind_of_the_list_is_said() {
        let every = [
            Error::UnknownProvider(String::new()),
            Error::UnknownFrame(String::new()),
            Error::NeedsEndpoint,
            Error::NeedsModel,
            Error::NotUsed("seed"),
            Error::InvalidEndpoint("x"),
            Error::MissingKey,
            Error::KeyForAnotherAddress,
            Error::InvalidKey("x"),
            Error::Picture("x"),
            Error::SourceSize {
                width: 1,
                height: 1,
                multiple: 16,
            },
            Error::Unauthorized,
            Error::RateLimited(None),
            Error::Provider {
                status: 500,
                reason: None,
            },
            Error::Unreachable,
            Error::CutOff,
            Error::BadResponse("x"),
            Error::TimedOut,
            Error::JobFailed,
            Error::InvalidRequest("x"),
            Error::Data("x"),
            Error::Io(io::ErrorKind::NotFound),
        ];
        let said: std::collections::BTreeSet<&str> = every.iter().map(Error::kind).collect();
        let listed: std::collections::BTreeSet<&str> = KINDS.into_iter().collect();
        assert_eq!(said, listed);
    }
}
