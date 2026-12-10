//! Why a speech model did not listen or speak. The texts are fixed and the kinds are what a log line
//! carries: neither holds a path, a word the person said or a message of the runtime.

use soyeht_voice::Help;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpeechModelError {
    /// A file of the model is missing, or is not one this build reads.
    Files,
    /// The ONNX Runtime is not installed, or will not load.
    Runtime,
    /// The runtime needs a system library that this computer does not have (on Windows, the
    /// Visual C++ runtime).
    RuntimeLibrary,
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
    /// What the person can do about it, when there is something.
    pub fn help(self) -> Option<Help> {
        match self {
            Self::RuntimeLibrary => Some(Help::RuntimeLibrary),
            _ => None,
        }
    }

    pub fn kind(self) -> &'static str {
        match self {
            Self::Files => "files",
            Self::Runtime => "runtime",
            Self::RuntimeLibrary => "runtime_library",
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
        let plain = match self {
            // Its sentence is its `Help`'s.
            Self::RuntimeLibrary => return fmt::Display::fmt(&Help::RuntimeLibrary, formatter),
            Self::Files => {
                "The files of the speech model are missing or are not the ones expected."
            }
            Self::Runtime => "The ONNX Runtime is not installed, or cannot be loaded.",
            Self::Load => "The speech model could not be loaded.",
            Self::Run => "The speech model did not run.",
            Self::Cancelled => "The speech model was told to stop.",
            Self::NothingToSay => "There is nothing to say.",
            Self::NoVoice => "No voice is available for this language.",
        };
        formatter.write_str(plain)
    }
}

impl std::error::Error for SpeechModelError {}

impl soyeht_platform::log::Failure for SpeechModelError {
    fn failure_kind(&self) -> String {
        self.kind().to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use soyeht_voice::System;

    #[test]
    fn a_missing_system_library_has_its_own_kind_and_the_help_of_the_guidance() {
        let error = SpeechModelError::RuntimeLibrary;
        assert_eq!(error.kind(), "runtime_library");
        assert_eq!(error.help(), Some(Help::RuntimeLibrary));
        assert_eq!(
            error.to_string(),
            Help::RuntimeLibrary.text(System::current()),
            "the sentence and the button that goes with it come from one place"
        );
        assert_ne!(error.to_string(), SpeechModelError::Runtime.to_string());
        assert_eq!(SpeechModelError::Runtime.help(), None);
    }
}
