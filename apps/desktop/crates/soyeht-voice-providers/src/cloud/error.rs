//! What went wrong with a provider, without the provider's own text: an error body can echo part of
//! the key or of the audio that was sent. The texts are the Apple clients' (`CloudSpeechError`), so a
//! person reads the same words on every device.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CloudSpeechError {
    /// The configuration cannot be used; the reason is one of its own fixed texts.
    InvalidConfiguration(&'static str),
    MissingKey,
    /// The key store could not be read.
    KeyStore,
    Rejected(u16),
    /// The provider answered with a redirect, which is never followed.
    Redirected,
    ResponseTooLarge,
    /// The provider did not finish answering within the deadline of the request.
    TimedOut,
    /// The caller asked to stop the request before it finished.
    Cancelled,
    /// The recording could not be written to disk to send it.
    UploadWrite,
    /// The provider could not be reached.
    Unreachable,
    BadResponse,
    /// The provider has no model for what was asked.
    NotOffered,
    EmptyText,
    NoVoice,
    NoAudio,
    /// The audio the provider returned is not one this client reads.
    UnsupportedAudio(String),
}

impl CloudSpeechError {
    /// The name that a log line carries: a kind, never the provider's words.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::InvalidConfiguration(_) => "invalid_configuration",
            Self::MissingKey => "missing_key",
            Self::KeyStore => "key_store",
            Self::Rejected(_) => "rejected",
            Self::Redirected => "redirected",
            Self::ResponseTooLarge => "response_too_large",
            Self::TimedOut => "timed_out",
            Self::Cancelled => "cancelled",
            Self::UploadWrite => "upload_write",
            Self::Unreachable => "unreachable",
            Self::BadResponse => "bad_response",
            Self::NotOffered => "not_offered",
            Self::EmptyText => "empty_text",
            Self::NoVoice => "no_voice",
            Self::NoAudio => "no_audio",
            Self::UnsupportedAudio(_) => "unsupported_audio",
        }
    }
}

impl fmt::Display for CloudSpeechError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidConfiguration(problem) => formatter.write_str(problem),
            Self::MissingKey => formatter.write_str("Add the provider's API key first."),
            Self::KeyStore => formatter.write_str("Could not access the protected key."),
            Self::Rejected(401 | 403) => formatter.write_str("The provider did not accept the key."),
            Self::Rejected(429) => {
                formatter.write_str("The provider is limiting requests. Try again in a moment.")
            }
            Self::Rejected(status) => {
                write!(formatter, "The provider answered with an error (HTTP {status}).")
            }
            Self::Redirected => formatter.write_str(
                "The provider's address redirects to another one. Enter the address the provider gives for its API; a recording, a text or a key is never sent to a different one.",
            ),
            Self::ResponseTooLarge => formatter.write_str("The provider's answer is too large."),
            Self::TimedOut => formatter.write_str("The provider did not answer in time."),
            Self::Cancelled => formatter.write_str("The request was cancelled."),
            Self::UploadWrite => formatter.write_str(
                "The recording could not be saved to send it. Check that the disk has free space.",
            ),
            Self::Unreachable => formatter.write_str("The provider could not be reached."),
            Self::BadResponse => formatter.write_str("The provider's answer could not be read."),
            Self::NotOffered => formatter.write_str("This provider does not offer that."),
            Self::EmptyText => formatter.write_str("There is nothing to say."),
            Self::NoVoice => formatter.write_str("No voice is available for this language."),
            Self::NoAudio => formatter.write_str("The voice returned no audio."),
            Self::UnsupportedAudio(reason) => {
                write!(formatter, "The voice returned audio that cannot be read: {reason}")
            }
        }
    }
}

impl std::error::Error for CloudSpeechError {}

impl soyeht_platform::log::Failure for CloudSpeechError {
    fn failure_kind(&self) -> String {
        self.kind().to_owned()
    }
}
