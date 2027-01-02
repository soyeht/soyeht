use soyeht_protocol::{ErrorKind, RpcError, handshake::PANE_BINDING_NOT_CURRENT};
use std::{fmt, io};

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    Protocol(soyeht_protocol::Error),
    Json(serde_json::Error),
    Remote(RpcError),
    UnexpectedFrame,
    RequestIdExhausted,
    AttemptsExhausted,
    ResponseMissingResult,
    InvalidArguments(String),
    MissingArgument,
    MissingDataDirectory,
    MissingBinding,
    MissingPaneBinding,
    PaneBindingNotCurrent,
    Service(soyeht_service::Error),
    Image(soyeht_image::Error),
    AvatarBuild(soyeht_avatar_build::Error),
    /// The program that finds faces failed or could not run: what it said, and the kind it gave.
    AvatarProgram {
        message: String,
        kind: Option<String>,
        frame: Option<String>,
    },
    EngineUnavailable(Box<Error>),
}

impl Error {
    /// The error of a program in a terminal pane: a refusal of its binding by the engine means
    /// the binding is not current (ADR 0165), and any other error is itself.
    pub fn for_pane_binding(self) -> Self {
        match self {
            Self::Remote(refused) if refused.data.kind == ErrorKind::Unauthorized => {
                Self::PaneBindingNotCurrent
            }
            other => other,
        }
    }

    /// The stable kind of a failed avatar build or frame edit, which an engine that started it reads.
    pub fn avatar_build_kind(&self) -> Option<&str> {
        match self {
            Self::AvatarBuild(error) => Some(error.kind()),
            Self::Image(error) => Some(error.kind()),
            Self::AvatarProgram { kind, .. } => kind.as_deref(),
            _ => None,
        }
    }

    /// What a failed command prints on standard error: its message and, for a build, the stable
    /// kind the engine that started it reads.
    pub fn report(&self) -> serde_json::Value {
        let mut report = serde_json::json!({"error": self.to_string()});
        if let Some(kind) = self.avatar_build_kind() {
            report["kind"] = kind.into();
        }
        // The frame a build refused, which the engine may make again.
        let frame = match self {
            Self::AvatarBuild(error) => error.frame(),
            Self::AvatarProgram { frame, .. } => frame.as_deref(),
            _ => None,
        };
        if let Some(frame) = frame {
            report["frame"] = frame.into();
        }
        report
    }

    pub fn io_kind(&self) -> Option<io::ErrorKind> {
        match self {
            Self::Io(error) => Some(error.kind()),
            Self::Protocol(soyeht_protocol::Error::Io(error)) => Some(error.kind()),
            Self::EngineUnavailable(error) => error.io_kind(),
            _ => None,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => error.fmt(formatter),
            Self::Protocol(error) => write!(formatter, "protocol: {error}"),
            Self::Json(error) => write!(formatter, "JSON: {error}"),
            Self::Remote(error) => {
                write!(formatter, "remote error {}: {}", error.code, error.message)
            }
            Self::UnexpectedFrame => {
                formatter.write_str("engine closed or sent an unexpected binary frame")
            }
            Self::RequestIdExhausted => formatter.write_str("request identifiers exhausted"),
            Self::AttemptsExhausted => formatter.write_str("request attempts exhausted"),
            Self::ResponseMissingResult => formatter.write_str("response has no result"),
            Self::InvalidArguments(message) => formatter.write_str(message),
            Self::MissingArgument => formatter.write_str("missing command-line argument"),
            Self::MissingDataDirectory => formatter.write_str("missing data directory"),
            Self::MissingBinding => {
                formatter.write_str("SOYEHT_MCP_BINDING is required with --bound")
            }
            Self::MissingPaneBinding => formatter.write_str(
                "this program is not attached to a Soyeht pane: SOYEHT_PANE_BINDING is not set; \
start it from a Soyeht terminal pane",
            ),
            Self::PaneBindingNotCurrent => formatter.write_str(PANE_BINDING_NOT_CURRENT),
            Self::Service(error) => write!(formatter, "service: {error}"),
            Self::Image(error) => error.fmt(formatter),
            Self::AvatarBuild(error) => error.fmt(formatter),
            Self::AvatarProgram { message, .. } => formatter.write_str(message),
            Self::EngineUnavailable(error) => {
                write!(formatter, "cannot connect to the engine: {error}")?;
                if matches!(
                    error.io_kind(),
                    Some(io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused)
                ) {
                    formatter.write_str("; open Soyeht or run `soyeht service start`")?;
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Protocol(error) => Some(error),
            Self::Json(error) => Some(error),
            Self::Image(error) => Some(error),
            Self::AvatarBuild(error) => Some(error),
            Self::EngineUnavailable(error) => Some(error),
            _ => None,
        }
    }
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<soyeht_protocol::Error> for Error {
    fn from(error: soyeht_protocol::Error) -> Self {
        Self::Protocol(error)
    }
}

impl From<soyeht_service::Error> for Error {
    fn from(error: soyeht_service::Error) -> Self {
        Self::Service(error)
    }
}

impl From<soyeht_image::Error> for Error {
    fn from(error: soyeht_image::Error) -> Self {
        Self::Image(error)
    }
}

impl From<soyeht_avatar_build::Error> for Error {
    fn from(error: soyeht_avatar_build::Error) -> Self {
        Self::AvatarBuild(error)
    }
}

impl From<serde_json::Error> for Error {
    fn from(error: serde_json::Error) -> Self {
        Self::Json(error)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refused_frame_is_named_in_the_report_the_engine_reads() {
        let refused = Error::AvatarBuild(soyeht_avatar_build::Error::LipsOutside("A".into()));
        let report = refused.report();
        assert_eq!(
            (report["kind"].as_str(), report["frame"].as_str()),
            (Some("lips_outside"), Some("A"))
        );
        // A failure that is not about one frame names none.
        let small = Error::AvatarBuild(soyeht_avatar_build::Error::FaceTooSmall).report();
        assert!(small.get("frame").is_none());
        let program = Error::AvatarProgram {
            message: "lips outside".into(),
            kind: Some("lips_outside".into()),
            frame: Some("A".into()),
        }
        .report();
        assert_eq!(
            (program["kind"].as_str(), program["frame"].as_str()),
            (Some("lips_outside"), Some("A"))
        );
        let no_frame = Error::AvatarProgram {
            message: "missing".into(),
            kind: Some("model_missing".into()),
            frame: None,
        }
        .report();
        assert!(no_frame.get("frame").is_none());
        assert!(
            Error::Io(io::Error::from(io::ErrorKind::NotFound))
                .report()
                .get("kind")
                .is_none()
        );
    }

    #[test]
    fn engine_unavailable_advises_starting_only_when_no_engine_listens() {
        for error in [
            Error::Io(io::Error::from(io::ErrorKind::NotFound)),
            Error::Io(io::Error::from(io::ErrorKind::ConnectionRefused)),
            Error::Protocol(soyeht_protocol::Error::Io(io::Error::from(
                io::ErrorKind::NotFound,
            ))),
        ] {
            let text = Error::EngineUnavailable(Box::new(error)).to_string();
            assert!(
                text.ends_with("; open Soyeht or run `soyeht service start`"),
                "{text}"
            );
        }
        for error in [
            Error::Io(io::Error::from(io::ErrorKind::PermissionDenied)),
            Error::UnexpectedFrame,
        ] {
            let text = Error::EngineUnavailable(Box::new(error)).to_string();
            assert!(!text.contains("soyeht service start"), "{text}");
        }
    }
}
