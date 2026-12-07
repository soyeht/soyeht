//! Why a speech model did not listen or speak. The texts are fixed and the kinds are what a log line
//! carries: neither holds a path, a word the person said or a message of the runtime.

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpeechModelError {
    /// A file of the model is missing, or is not one this build reads.
    Files,
    /// The ONNX Runtime is not installed, or will not load.
    Runtime,
    /// The runtime would not load the model.
    Load,
    /// The model did not run.
    Run,
    /// The caller no longer wanted the answer.
    Cancelled,
    /// There is nothing to say, or nothing in the text a voice can say.
    NothingToSay,
    /// The voice is not one of the model's.
    NoVoice,
}

impl SpeechModelError {
    pub fn kind(self) -> &'static str {
        match self {
            Self::Files => "files",
            Self::Runtime => "runtime",
            Self::Load => "load",
            Self::Run => "run",
            Self::Cancelled => "cancelled",
            Self::NothingToSay => "nothing_to_say",
            Self::NoVoice => "no_voice",
        }
    }
}

impl fmt::Display for SpeechModelError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Files => {
                "The files of the speech model are missing or are not the ones expected."
            }
            Self::Runtime => "The ONNX Runtime is not installed, or cannot be loaded.",
            Self::Load => "The speech model could not be loaded.",
            Self::Run => "The speech model did not run.",
            Self::Cancelled => "The speech model was told to stop.",
            Self::NothingToSay => "There is nothing to say.",
            Self::NoVoice => "No voice is available for this language.",
        })
    }
}

impl std::error::Error for SpeechModelError {}

impl soyeht_platform::log::Failure for SpeechModelError {
    fn failure_kind(&self) -> String {
        self.kind().to_owned()
    }
}
