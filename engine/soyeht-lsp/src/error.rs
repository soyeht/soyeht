use std::fmt;

#[derive(Debug)]
pub enum Error {
    HeaderTooLarge,
    MessageTooLarge,
    InvalidHeader,
    MissingContentLength,
    DuplicateContentLength,
    InvalidJson(serde_json::Error),
    RequestLimit,
    RequestIdExhausted,
    InvalidPayload(&'static str),
    Transport(String),
    /// The server took nothing of what it was sent for too long.
    Stalled,
    /// The server did not start: its answer to `initialize` was an error.
    Refused(String),
}

impl Error {
    /// The kind of the failure, for a log line: it names no path and no text of the server.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::HeaderTooLarge
            | Self::InvalidHeader
            | Self::MissingContentLength
            | Self::DuplicateContentLength => "lsp_header",
            Self::MessageTooLarge => "lsp_message_too_large",
            Self::InvalidJson(_) | Self::InvalidPayload(_) => "lsp_payload",
            Self::RequestLimit | Self::RequestIdExhausted => "lsp_request_limit",
            Self::Transport(_) => "lsp_transport",
            Self::Stalled => "lsp_stalled",
            Self::Refused(_) => "lsp_refused",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::HeaderTooLarge => formatter.write_str("LSP header exceeds its byte limit"),
            Self::MessageTooLarge => formatter.write_str("LSP message exceeds its byte limit"),
            Self::InvalidHeader => formatter.write_str("LSP header is malformed"),
            Self::MissingContentLength => formatter.write_str("LSP message has no content length"),
            Self::DuplicateContentLength => {
                formatter.write_str("LSP message repeats content length")
            }
            Self::InvalidJson(error) => write!(formatter, "invalid LSP JSON: {error}"),
            Self::RequestLimit => formatter.write_str("too many LSP requests are pending"),
            Self::RequestIdExhausted => formatter.write_str("LSP request ID space is exhausted"),
            Self::InvalidPayload(field) => write!(formatter, "LSP payload has an invalid {field}"),
            Self::Stalled => formatter.write_str("the language server stopped reading its input"),
            Self::Refused(message) => {
                write!(formatter, "the language server refused to start: {message}")
            }
            Self::Transport(message) => write!(formatter, "LSP transport failed: {message}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::InvalidJson(error) => Some(error),
            _ => None,
        }
    }
}

impl From<serde_json::Error> for Error {
    fn from(error: serde_json::Error) -> Self {
        Self::InvalidJson(error)
    }
}

pub type Result<T> = std::result::Result<T, Error>;
