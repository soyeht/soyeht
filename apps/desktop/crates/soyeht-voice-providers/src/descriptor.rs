//! What the voice screen shows about a provider before the person chooses it: its name, what it does,
//! its license, whether it needs a model installed or someone else's computer. The same words and the
//! same fields as the Apple clients' descriptors (`DictationEngine`, `SpeechSynthesisProvider`): the
//! catalogue is the only list of providers, and nothing else knows one by name.

use crate::cloud::CloudSpeechConfiguration;
use soyeht_voice_models::catalogue::PinnedModel;

/// What a cloud provider receives, named before the first use so the person agrees to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloudPayload {
    /// The person's voice, recorded while they talk.
    Audio,
    /// The words the person added to help the recognizer spell their names and terms.
    Vocabulary,
    /// The words to speak.
    Text,
}

/// A provider that runs on someone else's computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloudProviderInfo {
    /// The host that receives the request, for example `api.example.com`.
    pub host: String,
    pub sends: Vec<CloudPayload>,
    pub terms_url: Option<String>,
    /// Whether the provider wants an API key before it answers.
    pub requires_key: bool,
    /// What is sent leaves this computer in clear: the address is plain HTTP to another machine.
    pub sent_unencrypted: bool,
}

impl CloudProviderInfo {
    /// What a cloud provider receives, in one sentence the screen shows before the first use
    /// (ADR 0166 section 8): the same words as the Apple clients' `AvatarProviderRow.disclosure`.
    pub fn disclosure(&self) -> String {
        let parts: Vec<&str> = [
            CloudPayload::Audio,
            CloudPayload::Vocabulary,
            CloudPayload::Text,
        ]
        .into_iter()
        .filter(|payload| self.sends.contains(payload))
        .map(|payload| match payload {
            CloudPayload::Audio => "your voice",
            CloudPayload::Vocabulary => "your vocabulary",
            CloudPayload::Text => "the words it speaks or hears",
        })
        .collect();
        let route = if self.sent_unencrypted {
            " It is sent over plain HTTP: others can read it."
        } else {
            ""
        };
        format!("Sends {} to {}.{route}", parts.join(", "), self.host)
    }
}

/// What a provider of the person's own receives, for everything it offers: the recording and the
/// vocabulary when it hears, the words when it speaks.
pub fn cloud_disclosure(configuration: &CloudSpeechConfiguration) -> CloudProviderInfo {
    let mut sends = Vec::new();
    if configuration.transcribes() {
        sends.extend([CloudPayload::Audio, CloudPayload::Vocabulary]);
    }
    if configuration.speaks() {
        sends.push(CloudPayload::Text);
    }
    cloud_info(configuration, sends)
}

/// The license a provider, or the service it reaches, is under. `commercial_use` is false for
/// research-only terms and none when the terms are not known. It is data: nothing enforces it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderLicense {
    pub name: String,
    pub url: Option<String>,
    pub commercial_use: Option<bool>,
}

/// "Research use only (name)" for the first of `licenses` whose terms do not allow commercial use,
/// the label ADR 0166 section 8 asks for before the first use. Terms that are not known say nothing.
pub fn research_label(licenses: &[&ProviderLicense]) -> Option<String> {
    licenses
        .iter()
        .find(|license| license.commercial_use == Some(false))
        .map(|license| format!("Research use only ({})", license.name))
}

/// Why a provider cannot be used on this system, or that it can.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Availability {
    Available,
    Unavailable(String),
}

/// One voice a provider can speak with; `language` is a BCP-47 tag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpeechVoice {
    pub id: String,
    pub name: String,
    pub language: String,
}

/// What the two kinds of provider have in common.
#[derive(Debug, Clone, PartialEq)]
pub struct ProviderInfo {
    pub id: String,
    pub name: String,
    pub summary: String,
    pub license: ProviderLicense,
    /// Set when the provider needs a model installed before it can run: the install is the model
    /// store's, and nothing is fetched before the person asks.
    pub model: Option<&'static PinnedModel>,
    /// Set when the provider is someone else's computer.
    pub cloud: Option<CloudProviderInfo>,
}

/// How a recognizer is made.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum RecognizerSource {
    Whisper,
    Cloud(CloudSpeechConfiguration),
}

#[derive(Debug, Clone, PartialEq)]
pub struct RecognizerProvider {
    pub info: ProviderInfo,
    /// The languages the person may choose, as BCP-47 tags; recognizing with none chosen is the
    /// recognizer's own detection.
    pub languages: Vec<String>,
    /// Whether the person's vocabulary goes along (Whisper small here is not told it).
    pub uses_vocabulary: bool,
    pub(crate) source: RecognizerSource,
}

/// How a voice is made.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SynthesizerSource {
    Kokoro,
    Cloud(CloudSpeechConfiguration),
}

#[derive(Debug, Clone, PartialEq)]
pub struct SynthesizerProvider {
    pub info: ProviderInfo,
    /// The voices of the provider, first the default one.
    pub voices: Vec<SpeechVoice>,
    pub(crate) source: SynthesizerSource,
}

fn license_of(model: &PinnedModel) -> ProviderLicense {
    ProviderLicense {
        name: model.license.to_owned(),
        url: Some(model.license_url.to_owned()),
        commercial_use: Some(model.commercial_use),
    }
}

fn cloud_info(
    configuration: &CloudSpeechConfiguration,
    sends: Vec<CloudPayload>,
) -> CloudProviderInfo {
    CloudProviderInfo {
        host: configuration.host(),
        sends,
        terms_url: configuration.terms_url.clone(),
        requires_key: configuration.requires_key,
        sent_unencrypted: configuration.sent_unencrypted(),
    }
}

fn provider_terms(configuration: &CloudSpeechConfiguration) -> ProviderLicense {
    ProviderLicense {
        name: "The provider's terms".to_owned(),
        url: configuration.terms_url.clone(),
        commercial_use: None,
    }
}

impl RecognizerProvider {
    /// Whisper small on this device: it needs the model, no key, and sends nothing anywhere.
    pub(crate) fn whisper(model: &'static PinnedModel) -> Self {
        Self {
            info: ProviderInfo {
                id: model.id.to_owned(),
                name: model.name.to_owned(),
                summary: "Listens on this device, in English, Portuguese and many other languages, with no key and nothing sent anywhere.".to_owned(),
                license: license_of(model),
                model: Some(model),
                cloud: None,
            },
            languages: crate::cloud::default_languages(),
            uses_vocabulary: false,
            source: RecognizerSource::Whisper,
        }
    }

    /// The recognizer of a cloud configuration, or none when the provider has no model that
    /// transcribes. What it sends is the recording and the person's vocabulary, which goes along as
    /// the prompt that biases the transcript.
    pub(crate) fn cloud(configuration: &CloudSpeechConfiguration) -> Option<Self> {
        configuration.transcribes().then(|| Self {
            info: ProviderInfo {
                id: configuration.id.clone(),
                name: configuration.name.clone(),
                summary: format!(
                    "Transcribes through {}. Your recording and your vocabulary are sent there.",
                    configuration.host()
                ),
                license: provider_terms(configuration),
                model: None,
                cloud: Some(cloud_info(
                    configuration,
                    vec![CloudPayload::Audio, CloudPayload::Vocabulary],
                )),
            },
            languages: configuration.languages.clone(),
            uses_vocabulary: true,
            source: RecognizerSource::Cloud(configuration.clone()),
        })
    }
}

impl SynthesizerProvider {
    /// The English voices of Kokoro: `a` is American and `b` British, `f` female and `m` male. There
    /// is no other language, as on the Apple clients: the phonemizer the others need (espeak-ng) is
    /// GPL and is not used (ADR 0149).
    pub(crate) fn kokoro(model: &'static PinnedModel) -> Self {
        let voices = soyeht_voice_models::kokoro_voice_ids()
            .map(|id| SpeechVoice {
                id: id.to_owned(),
                name: display_name(id),
                language: if id.starts_with('b') {
                    "en-GB"
                } else {
                    "en-US"
                }
                .to_owned(),
            })
            .collect();
        Self {
            info: ProviderInfo {
                id: model.id.to_owned(),
                name: model.name.to_owned(),
                summary: "Speaks English on this device, with no key and nothing sent anywhere."
                    .to_owned(),
                license: license_of(model),
                model: Some(model),
                cloud: None,
            },
            voices,
            source: SynthesizerSource::Kokoro,
        }
    }

    /// The voice of a cloud configuration, or none when the provider has no model that speaks. Its
    /// text is what it sends.
    pub(crate) fn cloud(configuration: &CloudSpeechConfiguration) -> Option<Self> {
        configuration.speaks().then(|| Self {
            info: ProviderInfo {
                id: configuration.id.clone(),
                name: configuration.name.clone(),
                summary: format!(
                    "Speaks through {}. Your text is sent there.",
                    configuration.host()
                ),
                license: provider_terms(configuration),
                model: None,
                cloud: Some(cloud_info(configuration, vec![CloudPayload::Text])),
            },
            voices: configuration
                .voices
                .iter()
                .map(|voice| SpeechVoice {
                    id: voice.clone(),
                    name: voice.clone(),
                    language: "und".to_owned(),
                })
                .collect(),
            source: SynthesizerSource::Cloud(configuration.clone()),
        })
    }
}

/// `af_heart` is "Heart", `bm_george` is "George".
fn display_name(id: &str) -> String {
    let name = id.rsplit('_').next().unwrap_or(id);
    let mut letters = name.chars();
    letters
        .next()
        .map(|first| first.to_uppercase().chain(letters).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_voice_is_named_by_what_follows_its_prefix() {
        assert_eq!(display_name("af_heart"), "Heart");
        assert_eq!(display_name("bm_george"), "George");
        assert_eq!(display_name(""), "");
    }

    #[test]
    fn a_provider_says_what_it_receives_for_all_it_offers_and_how_it_is_sent() {
        let mut configuration: CloudSpeechConfiguration = serde_json::from_value(serde_json::json!({
            "id": "cloud.example", "name": "Example", "baseURL": "https://speech.example.com/v1",
            "requiresKey": true, "transcriptionModel": "listen-1", "speechModel": "speak-1",
            "voices": ["river"],
        }))
        .unwrap();
        assert_eq!(
            cloud_disclosure(&configuration).disclosure(),
            "Sends your voice, your vocabulary, the words it speaks or hears to speech.example.com."
        );
        configuration.transcription_model = None;
        configuration.base_url = "http://192.168.1.20:8880/v1".to_owned();
        configuration.requires_key = false;
        assert_eq!(
            cloud_disclosure(&configuration).disclosure(),
            "Sends the words it speaks or hears to 192.168.1.20. It is sent over plain HTTP: others can read it."
        );
    }
}
