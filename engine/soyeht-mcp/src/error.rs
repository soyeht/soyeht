use soyeht_protocol::RpcError;
use std::{fmt, io};

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    Json(serde_json::Error),
    Protocol(soyeht_protocol::Error),
    Remote(RpcError),
    /// The arguments of a call do not fit its tool; the text says which and why, for the model.
    InvalidArguments(String),
    UnexpectedFrame,
    IncompleteLine,
    RequestIdExhausted,
    ResponseMissingResult,
    ResponseMissingAttachment,
    /// The name a call gave, which no tool has.
    UnknownTool(String),
    /// A tool this pane's role is not offered.
    ToolForbidden(&'static str),
    /// A tool that acts on the pane's current task, called by a pane that has none.
    TaskContextRequired(&'static str),
    /// The engine did not answer within the call timeout; the call may still have taken effect.
    TimedOut,
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => error.fmt(formatter),
            Self::Json(error) => write!(formatter, "JSON: {error}"),
            Self::Protocol(error) => write!(formatter, "protocol: {error}"),
            Self::Remote(error) => {
                write!(formatter, "remote error {}: {}", error.code, error.message)
            }
            Self::InvalidArguments(message) => formatter.write_str(message),
            Self::UnexpectedFrame => formatter.write_str("unexpected engine frame"),
            Self::IncompleteLine => formatter.write_str("incomplete JSON-RPC line"),
            Self::RequestIdExhausted => formatter.write_str("request identifiers exhausted"),
            Self::ResponseMissingResult => formatter.write_str("engine response has no result"),
            Self::ResponseMissingAttachment => {
                formatter.write_str("engine response has no screenshot attachment")
            }
            Self::UnknownTool(name) => write!(formatter, "no tool is named `{name}`"),
            Self::ToolForbidden(name) => {
                write!(
                    formatter,
                    "`{name}` is not offered to this pane: its role cannot use it"
                )
            }
            Self::TaskContextRequired(name) => write!(
                formatter,
                "`{name}` acts on this pane's current task and the pane has none; a task reaches \
                 the pane in a prompt, or through task_next"
            ),
            Self::TimedOut => formatter.write_str(
                "the call took too long and may still have an effect; check the current state \
                 before trying again",
            ),
        }
    }
}

/// A failure the service cannot give the model logs as its class, never its message.
impl Error {
    pub fn io_kind(&self) -> Option<io::ErrorKind> {
        match self {
            Self::Io(error) => Some(error.kind()),
            Self::Protocol(soyeht_protocol::Error::Io(error)) => Some(error.kind()),
            _ => None,
        }
    }
}

impl soyeht_platform::log::Failure for Error {
    fn failure_kind(&self) -> String {
        match self {
            Self::Io(error) => format!("io:{:?}", error.kind()),
            Self::Json(_) => "json".to_owned(),
            Self::Protocol(_) => "protocol".to_owned(),
            Self::Remote(_) => "remote".to_owned(),
            Self::UnexpectedFrame => "unexpected_frame".to_owned(),
            Self::IncompleteLine => "incomplete_line".to_owned(),
            Self::RequestIdExhausted => "request_id_exhausted".to_owned(),
            Self::ResponseMissingResult => "response_missing_result".to_owned(),
            Self::ResponseMissingAttachment => "response_missing_attachment".to_owned(),
            Self::TimedOut => "timed_out".to_owned(),
            Self::InvalidArguments(_)
            | Self::UnknownTool(_)
            | Self::ToolForbidden(_)
            | Self::TaskContextRequired(_) => "invalid_request".to_owned(),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Json(error) => Some(error),
            Self::Protocol(error) => Some(error),
            _ => None,
        }
    }
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<serde_json::Error> for Error {
    fn from(error: serde_json::Error) -> Self {
        Self::Json(error)
    }
}

impl From<soyeht_protocol::Error> for Error {
    fn from(error: soyeht_protocol::Error) -> Self {
        Self::Protocol(error)
    }
}

pub type Result<T> = std::result::Result<T, Error>;
