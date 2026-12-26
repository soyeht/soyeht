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

/// What the voice test says when the chosen voice is not ready.
pub const VOICE_TEST_NOT_READY: &str = "Choose a voice that is ready first.";

/// Shown when another device updated the binding while this screen was open.
pub const STALE_VERSION: &str = "This workspace's avatar was changed elsewhere; the new settings were loaded and your changes were kept, so you can save again.";

/// The languages a recognizer is offered in (`x-clientPolicy.voice.cloudDefaultLanguages`), each in its
/// own words. This app has no system locale to ask, as the Mac's `Locale` does, so it names a
/// language as the Mac names it in its own tag.
const LANGUAGE_NAMES: [(&str, &str); 9] = [
    ("en-US", "English (United States)"),
    ("pt-BR", "Português (Brasil)"),
    ("es-ES", "Español (España)"),
    ("fr-FR", "Français (France)"),
    ("de-DE", "Deutsch (Deutschland)"),
    ("it-IT", "Italiano (Italia)"),
    ("ja-JP", "日本語（日本）"),
    ("ko-KR", "한국어(대한민국)"),
    ("zh-CN", "中文（中国大陆）"),
];

/// The name of a hearing language, or the tag itself when it is not one this app names.
pub fn language_name(tag: &str) -> String {
    LANGUAGE_NAMES
        .iter()
        .find(|(known, _)| *known == tag)
        .map_or_else(|| tag.to_owned(), |(_, name)| (*name).to_owned())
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
