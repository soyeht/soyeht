//! A cloud provider the person added: a base URL, the models it offers and a key, over the audio
//! endpoints that several providers share (`/audio/transcriptions` and `/audio/speech`). A provider
//! may offer only one of the two. The key is not part of it: it lives in a `ProviderKeyVault` under
//! `id`. The file it is saved in reads as the Apple clients' own (their `Codable` shape), and the rules
//! are theirs, held by the cases of `contracts/vectors/voice-providers.json`.

use super::error::CloudSpeechError;
use crate::vault::{KeyFailure, ProviderKeyVault};
use serde::{Deserialize, Serialize};
use soyeht_platform::secret::Secret;
use soyeht_protocol::client_policy::VOICE_CLOUD_DEFAULT_LANGUAGES;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudSpeechConfiguration {
    /// Names the provider in the catalogue and the key store, for example `cloud.my-provider`.
    pub id: String,
    pub name: String,
    /// The endpoint root, for example `https://api.example.com/v1`.
    #[serde(rename = "baseURL")]
    pub base_url: String,
    /// The model that transcribes, sent as `model` to `/audio/transcriptions`. None or empty when the
    /// provider does not transcribe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcription_model: Option<String>,
    /// The model that speaks, sent as `model` to `/audio/speech`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speech_model: Option<String>,
    /// The voices of the provider, first the default one.
    #[serde(default)]
    pub voices: Vec<String>,
    /// The languages offered for transcription, as BCP-47 tags.
    #[serde(default = "default_languages")]
    pub languages: Vec<String>,
    /// False for a server that takes no key, on the person's own machine or network.
    #[serde(default = "yes")]
    pub requires_key: bool,
    /// The provider's terms or privacy statement, shown with what the provider receives.
    #[serde(default, rename = "termsURL", skip_serializing_if = "Option::is_none")]
    pub terms_url: Option<String>,
}

/// Common languages offered when the person does not choose their own.
pub fn default_languages() -> Vec<String> {
    VOICE_CLOUD_DEFAULT_LANGUAGES
        .split('|')
        .map(str::to_owned)
        .collect()
}

fn yes() -> bool {
    true
}

const NOT_A_URL: &str = "The address must be a full URL such as https://api.example.com/v1.";
const NOT_HTTPS: &str =
    "The address must use https, unless the server runs on this computer or takes no key.";
const USERINFO: &str =
    "The address cannot hold a user name or a password. Put the key in the key field.";
const NO_MODEL: &str = "Name a model the provider uses to transcribe or to speak.";
const NO_VOICE: &str = "Name at least one voice for speech, or leave the speech model empty.";

/// The parts of an address that matter here.
struct Address<'a> {
    scheme: String,
    /// The scheme, the authority and nothing else.
    origin: &'a str,
    /// The authority holds a user name, or a user name and a password.
    userinfo: bool,
    host: &'a str,
    /// The path, with no trailing slash, and the query and fragment that follow it.
    path: &'a str,
    rest: &'a str,
}

fn is_blank_free(text: &str) -> bool {
    !text.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// `https://user@host:8080/v1?x#y` as its scheme, its host, its path and the rest.
fn parse(url: &str) -> Option<Address<'_>> {
    if !is_blank_free(url) {
        return None;
    }
    let (scheme, after) = url.split_once("://")?;
    if scheme.is_empty()
        || !scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
    {
        return None;
    }
    let end = after.find(['/', '?', '#']).unwrap_or(after.len());
    let (authority, tail) = after.split_at(end);
    let rest_at = tail.find(['?', '#']).unwrap_or(tail.len());
    let (path, rest) = tail.split_at(rest_at);
    let hostport = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let host = if let Some(bracketed) = hostport.strip_prefix('[') {
        bracketed.split_once(']')?.0
    } else {
        hostport.split_once(':').map_or(hostport, |(host, _)| host)
    };
    if host.is_empty() {
        return None;
    }
    Some(Address {
        scheme: scheme.to_ascii_lowercase(),
        origin: &url[..url.len() - after.len() + end],
        userinfo: authority.contains('@'),
        host,
        path: path.trim_end_matches('/'),
        rest,
    })
}

fn is_loopback(host: &str) -> bool {
    ["localhost", "127.0.0.1", "::1"]
        .iter()
        .any(|loopback| host.eq_ignore_ascii_case(loopback))
}

fn named(model: &Option<String>) -> bool {
    model.as_deref().is_some_and(|model| !model.is_empty())
}

/// The fields a saved entry has, by the names it is written with: what is in an entry beyond them is
/// another version's, and a write keeps it.
pub(crate) const FIELDS: [&str; 9] = [
    "id",
    "name",
    "baseURL",
    "transcriptionModel",
    "speechModel",
    "voices",
    "languages",
    "requiresKey",
    "termsURL",
];

impl CloudSpeechConfiguration {
    /// What a screen says it does, as the Apple clients' rows do: "Hears and speaks", "Hears" or
    /// "Speaks".
    pub fn offers(&self) -> &'static str {
        match (self.transcribes(), self.speaks()) {
            (true, true) => "Hears and speaks",
            (true, false) => "Hears",
            _ => "Speaks",
        }
    }

    pub fn transcribes(&self) -> bool {
        named(&self.transcription_model)
    }

    pub fn speaks(&self) -> bool {
        named(&self.speech_model)
    }

    /// Why this configuration cannot be used, or none. A key only travels over HTTPS or to this
    /// computer. Plain HTTP is for a server that takes no key (the person's own machine, or one on
    /// their own network) and for a loopback address.
    pub fn problem(&self) -> Option<&'static str> {
        let Some(address) = parse(&self.base_url) else {
            return Some(NOT_A_URL);
        };
        // The address is kept in the preferences in clear: a secret in it would be stored there.
        if address.userinfo {
            return Some(USERINFO);
        }
        match address.scheme.as_str() {
            "https" => {}
            "http" if !self.requires_key || is_loopback(address.host) => {}
            _ => return Some(NOT_HTTPS),
        }
        if !self.transcribes() && !self.speaks() {
            return Some(NO_MODEL);
        }
        if self.speaks() && self.voices.is_empty() {
            return Some(NO_VOICE);
        }
        None
    }

    /// What is sent leaves this computer over plain HTTP, readable on the way. A key never does
    /// (`problem` refuses it); this is the recording or the text sent to a server that takes none.
    pub fn sent_unencrypted(&self) -> bool {
        parse(&self.base_url)
            .is_some_and(|address| address.scheme == "http" && !is_loopback(address.host))
    }

    /// The host that receives the requests.
    pub fn host(&self) -> String {
        parse(&self.base_url).map_or_else(String::new, |address| address.host.to_owned())
    }

    /// The address of an endpoint: `name` after the base's path (a trailing slash of the base is not
    /// doubled), and the query of the base, if any, after it.
    pub fn endpoint(&self, name: &str) -> String {
        // `curl` reads a scheme in lowercase only.
        parse(&self.base_url).map_or_else(String::new, |address| {
            let origin = &address.origin[address.scheme.len()..];
            format!(
                "{}{origin}{}/{name}{}",
                address.scheme, address.path, address.rest
            )
        })
    }

    /// The key to send, or none when the provider takes none. Fails with why the provider cannot be
    /// used now: an address that is wrong, or a key that is not in the vault. This is the one place
    /// that decides it.
    pub fn credential(
        &self,
        vault: &dyn ProviderKeyVault,
    ) -> Result<Option<Secret>, CloudSpeechError> {
        if let Some(problem) = self.problem() {
            return Err(CloudSpeechError::InvalidConfiguration(problem));
        }
        if !self.requires_key {
            return Ok(None);
        }
        match vault.key(&self.id) {
            Ok(Some(key)) if !key.expose().is_empty() => Ok(Some(key)),
            Ok(_) => Err(CloudSpeechError::MissingKey),
            Err(KeyFailure::Storage | KeyFailure::InvalidKey | KeyFailure::InvalidProvider) => {
                Err(CloudSpeechError::KeyStore)
            }
        }
    }
}
