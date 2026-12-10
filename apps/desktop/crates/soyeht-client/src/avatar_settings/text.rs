//! The words of the avatar screen that both clients say: the persona it suggests, the sample line of
//! the voice test, and what stops Save (`contracts/vectors/avatar-settings.json`).

use soyeht_protocol::limits;

/// How an avatar speaks, which the engine does not add (ADR 0166 section 1): plain text the person
/// can keep, change or clear.
pub const PERSONA_SUGGESTION: &str = "Speak the way a person talks in a conversation: one to three short sentences, no Markdown and no lists. When something is easier to see than to hear, open a pane in this project to show it.";

/// What the voice test says, in the avatar's own name when it has one.
pub fn sample_line(name: &str) -> String {
    if name.is_empty() {
        "Hello. This is how I sound.".to_owned()
    } else {
        format!("Hello, I am {name}. This is how I sound.")
    }
}

/// Why the Save button is off. One rule for every client.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blocker {
    NoAvatar,
    NoAgent,
    AgentNotReady,
    NameBlank,
    NameTooLong,
    PersonaTooLong,
    HearingNotReady,
    VoiceNotReady,
}

impl Blocker {
    /// The sentence the bar under the screen shows.
    pub fn explanation(self) -> String {
        match self {
            Self::NoAvatar => "Choose an avatar, or upload a picture.".to_owned(),
            Self::NoAgent => "Choose the agent the avatar thinks with.".to_owned(),
            Self::AgentNotReady => {
                "This agent is not ready. Choose another or check it again.".to_owned()
            }
            Self::NameBlank => "Give the avatar a name.".to_owned(),
            Self::NameTooLong => format!(
                "A name takes at most {} characters.",
                limits::AVATAR_NAME_CHARS
            ),
            Self::PersonaTooLong => format!(
                "The persona takes at most {} characters.",
                limits::AVATAR_PERSONA_CHARS
            ),
            Self::HearingNotReady => {
                "The chosen hearing is not ready. Install it or choose another.".to_owned()
            }
            Self::VoiceNotReady => {
                "The chosen voice is not ready. Install it or choose another.".to_owned()
            }
        }
    }
}
