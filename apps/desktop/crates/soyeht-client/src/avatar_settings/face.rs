//! The face section of the avatar screen (contract 19 sections 9 to 11): what it says and offers
//! from what the screen knows, and the address a key is stored under. The Mac's and the phone's
//! screen (`AvatarFaceState`) say the same; the cases are `contracts/vectors/avatar-face.json`.

use crate::avatar_build::{BuildStep, face_caption, failure_text};
use soyeht_protocol::AvatarBuild;

const CHOOSE_A_PICTURE: &str = "Add or choose a picture first.";
const CANNOT_BUILD: &str = "This engine cannot make a face yet.";
const INSTALLING_MODELS: &str = "Installing the face models";
const MODELS_MISSING: &str = "The face models are not installed on the engine's computer.";
const CHOOSE_A_PROVIDER: &str = "Choose an image service.";
/// What a provider that needs a key says when the engine holds none for its address.
pub const NEEDS_KEY: &str =
    "This image service needs your key. It is kept on the engine's computer, and only there.";
const MADE: &str = "The face is made.";
pub const INSTALL_BUTTON: &str = "Install the face models";
pub const MAKE_BUTTON: &str = "Make the face";
pub const MAKE_AGAIN_BUTTON: &str = "Make the face again";
pub const TRY_AGAIN_BUTTON: &str = "Try again";
/// The words of the provider's rows (`labels` of the vector), which both clients draw.
pub const KEY_STORED: &str = "Your key is stored on the engine's computer.";
pub const KEY_ASKED: &str = "Your key";
pub const SAVE_KEY_BUTTON: &str = "Save the key";
pub const REMOVE_KEY_BUTTON: &str = "Remove the key";
pub const ADVANCED: &str = "Advanced";
pub const ADDRESS: &str = "Address";
pub const MODEL: &str = "Model";
pub const IMAGE_SERVICE: &str = "Image service";
/// The kind that says the engine's system has no runtime to make a face with.
const UNSUPPORTED: &str = "unsupported";

/// The face models of the engine's computer, as the screen reads them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModelFacts {
    pub known: bool,
    pub installed: bool,
    pub installing: bool,
    /// The kind the last install failed with, or why a model cannot be installed here.
    pub failure: Option<String>,
    pub step: Option<BuildStep>,
    /// What the models not installed weigh together.
    pub bytes: u64,
}

/// The provider chosen, and whether the engine holds its key for the address in use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProviderFacts {
    pub needs_key: bool,
    pub key_for_address: bool,
}

/// What the person chose in the face section: the provider, what is under "Advanced", and where a
/// call of the section is. The key is never held here: it is in its field until it is sent.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FaceDraft {
    /// The provider picked; the first of the catalogue until one is.
    pub provider: Option<String>,
    /// What the person typed for the address and the model; empty is the entry's own.
    pub endpoint: String,
    pub model: String,
    pub advanced: bool,
    /// A call of the section is in flight.
    pub busy: bool,
    /// Why the last call of the section did not happen, in the engine's words.
    pub failure: Option<String>,
    /// The provider the key field belongs to: what is typed there is for this one and no other.
    key_owner: Option<String>,
}

impl FaceDraft {
    /// The person picked a provider: its own address and model are the ones in use again.
    pub fn choose(&mut self, id: &str) {
        self.provider = Some(id.to_owned());
        self.endpoint.clear();
        self.model.clear();
        self.failure = None;
    }

    /// The provider picked is not in the catalogue any more: the first of it is in use, with its
    /// own address and model, and not what was typed for the one that went.
    pub fn forget_provider(&mut self) {
        self.provider = None;
        self.endpoint.clear();
        self.model.clear();
    }

    /// Whether the key field has to be emptied now, as it is drawn: what was typed in it was for
    /// another provider than `provider`, and a key typed for one is never stored under another.
    pub fn key_field_changed_owner(&mut self, provider: Option<&str>) -> bool {
        let changed = self.key_owner.as_deref() != provider;
        self.key_owner = provider.map(str::to_owned);
        changed
    }
}

/// What the face section knows.
#[derive(Debug, Clone, Default)]
pub struct FaceFacts {
    /// The avatar is saved in the library.
    pub avatar: bool,
    /// What the engine says of the avatar's build; `None` for an engine that does not build.
    pub build: Option<AvatarBuild>,
    pub step: Option<BuildStep>,
    pub models: ModelFacts,
    pub provider: Option<ProviderFacts>,
    /// A call of the screen is in flight.
    pub busy: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    None,
    InstallModels,
    MakeFace,
    TryAgain,
}

/// What the section says, offers and shows of a job's progress.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FaceState {
    pub caption: String,
    pub action: Action,
    pub button: Option<&'static str>,
    pub enabled: bool,
    /// How far a job has gone, as `(done, total)`.
    pub progress: Option<(u32, u32)>,
}

impl FaceState {
    fn said(caption: impl Into<String>) -> Self {
        Self {
            caption: caption.into(),
            action: Action::None,
            button: None,
            enabled: false,
            progress: None,
        }
    }

    fn offering(mut self, action: Action, button: &'static str, enabled: bool) -> Self {
        self.action = action;
        self.button = Some(button);
        self.enabled = enabled;
        self
    }

    /// The rules of the vector, first that applies.
    pub fn of(facts: &FaceFacts) -> Self {
        if !facts.avatar {
            return Self::said(CHOOSE_A_PICTURE);
        }
        let Some(build) = &facts.build else {
            return Self::said(CANNOT_BUILD);
        };
        if build.state == "building" {
            let mut state = Self::said(face_caption(Some(build), facts.step.as_ref()));
            state.progress = facts.step.as_ref().map(|step| (step.done, step.total));
            return state;
        }
        let models = &facts.models;
        if models.installing {
            let mut state = Self::said(models.step.as_ref().map_or_else(
                || INSTALLING_MODELS.to_owned(),
                |step| format!("{INSTALLING_MODELS} ({} of {})", step.done, step.total),
            ));
            state.progress = models.step.as_ref().map(|step| (step.done, step.total));
            return state;
        }
        if models.known && !models.installed {
            return Self::models_missing(models, facts.busy);
        }
        let keyed = facts
            .provider
            .is_some_and(|provider| !provider.needs_key || provider.key_for_address);
        if build.state == "ready" {
            let state = Self::said(MADE);
            return match facts.provider {
                Some(_) => {
                    state.offering(Action::MakeFace, MAKE_AGAIN_BUTTON, keyed && !facts.busy)
                }
                None => state,
            };
        }
        if facts.provider.is_none() {
            return Self::said(CHOOSE_A_PROVIDER);
        }
        if !keyed {
            return Self::said(NEEDS_KEY).offering(Action::MakeFace, MAKE_BUTTON, false);
        }
        let caption = face_caption(Some(build), None);
        if build.state == "none" {
            Self::said(caption).offering(Action::MakeFace, MAKE_BUTTON, !facts.busy)
        } else {
            Self::said(caption).offering(Action::TryAgain, TRY_AGAIN_BUTTON, !facts.busy)
        }
    }

    fn models_missing(models: &ModelFacts, busy: bool) -> Self {
        if models.failure.as_deref() == Some(UNSUPPORTED) {
            return Self::said(failure_text(UNSUPPORTED));
        }
        let caption = match &models.failure {
            Some(kind) => failure_text(kind).to_owned(),
            None => match size_text(models.bytes) {
                size if size.is_empty() => MODELS_MISSING.to_owned(),
                size => format!("{MODELS_MISSING} They are {size}."),
            },
        };
        Self::said(caption).offering(Action::InstallModels, INSTALL_BUTTON, !busy)
    }
}

/// What a provider receives and its terms, which the screen names before the first use.
pub fn disclosure(sends: &[String], license: &str, commercial_use: Option<bool>) -> String {
    let mut parts = vec![if sends.is_empty() {
        "Nothing leaves your computers.".to_owned()
    } else if sends.iter().any(|sent| sent == "picture") {
        "This service receives the picture and the instructions.".to_owned()
    } else {
        "This service receives the instructions.".to_owned()
    }];
    parts.push(format!("Terms: {license}."));
    if commercial_use == Some(false) {
        parts.push("Research use only.".to_owned());
    }
    parts.join(" ")
}

/// "about 29 MB", "less than 1 MB", and nothing for nothing: the download of the models.
pub fn size_text(bytes: u64) -> String {
    if bytes == 0 {
        return String::new();
    }
    // Nearest whole megabyte (decimal), without a float: add half before dividing.
    match (bytes + 500_000) / 1_000_000 {
        0 => "less than 1 MB".to_owned(),
        megabytes => format!("about {megabytes} MB"),
    }
}

/// What a key is stored under for an address: its host in lower case and its port, the scheme's own
/// when none is given (the engine's `host:port`); text that is not an address has none.
pub fn key_host(address: &str) -> Option<String> {
    let (scheme, rest) = address.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let authority = authority.rsplit('@').next()?;
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port))
            if !port.is_empty() && port.bytes().all(|byte| byte.is_ascii_digit()) =>
        {
            (host, port.parse::<u16>().ok())
        }
        _ => (
            authority,
            match scheme.to_ascii_lowercase().as_str() {
                "http" => Some(80),
                "https" => Some(443),
                _ => None,
            },
        ),
    };
    (!host.is_empty() && !host.contains(' ')).then_some(())?;
    Some(format!("{}:{}", host.to_ascii_lowercase(), port?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{cases, vector};
    use serde_json::Value;

    fn step(value: &Value) -> Option<BuildStep> {
        (!value.is_null()).then(|| BuildStep {
            stage: value["stage"].as_str().unwrap().to_owned(),
            done: u32::try_from(value["done"].as_u64().unwrap()).unwrap(),
            total: u32::try_from(value["total"].as_u64().unwrap()).unwrap(),
        })
    }

    fn facts(value: &Value) -> FaceFacts {
        let models = &value["models"];
        let provider = &value["provider"];
        FaceFacts {
            avatar: value["avatar"].as_bool().unwrap_or(false),
            build: (!value["build"].is_null())
                .then(|| serde_json::from_value(value["build"].clone()).unwrap()),
            step: step(&value["step"]),
            models: ModelFacts {
                known: models["known"].as_bool().unwrap_or(false),
                installed: models["installed"].as_bool().unwrap_or(false),
                installing: models["installing"].as_bool().unwrap_or(false),
                failure: models["failure"].as_str().map(str::to_owned),
                step: step(&models["step"]),
                bytes: models["bytes"].as_u64().unwrap_or(0),
            },
            provider: (provider["chosen"].as_bool() == Some(true)).then(|| ProviderFacts {
                needs_key: provider["needsKey"].as_bool().unwrap_or(false),
                key_for_address: provider["keyForAddress"].as_bool().unwrap_or(false),
            }),
            busy: value["busy"].as_bool().unwrap_or(false),
        }
    }

    #[test]
    fn the_face_section_says_and_offers_what_the_shared_vector_says() {
        for case in cases("avatar-face", "cases") {
            let name = case["name"].as_str().unwrap();
            let state = FaceState::of(&facts(&case["facts"]));
            assert_eq!(state.caption, case["caption"].as_str().unwrap(), "{name}");
            let action = match case["action"].as_str().unwrap() {
                "installModels" => Action::InstallModels,
                "makeFace" => Action::MakeFace,
                "tryAgain" => Action::TryAgain,
                _ => Action::None,
            };
            assert_eq!(state.action, action, "{name}");
            assert_eq!(state.button, case["button"].as_str(), "{name}");
            assert_eq!(
                state.enabled,
                case["enabled"].as_bool().unwrap_or(false),
                "{name}"
            );
            let progress = (!case["progress"].is_null()).then(|| {
                (
                    u32::try_from(case["progress"]["done"].as_u64().unwrap()).unwrap(),
                    u32::try_from(case["progress"]["total"].as_u64().unwrap()).unwrap(),
                )
            });
            assert_eq!(state.progress, progress, "{name}");
        }
        for case in cases("avatar-face", "sizes") {
            assert_eq!(
                size_text(case["bytes"].as_u64().unwrap()),
                case["text"].as_str().unwrap()
            );
        }
    }

    #[test]
    fn an_address_is_stored_under_its_host_and_port_as_the_shared_vector_says() {
        for case in cases("avatar-face", "hostKeys") {
            let address = case["address"].as_str().unwrap();
            assert_eq!(
                key_host(address).as_deref(),
                case["key"].as_str(),
                "{address}"
            );
        }
    }

    #[test]
    fn the_words_of_the_service_rows_and_what_a_service_says_first_are_the_vectors() {
        let labels = &vector("avatar-face")["labels"];
        for (key, text) in [
            ("imageService", IMAGE_SERVICE),
            ("keyStored", KEY_STORED),
            ("keyAsked", KEY_ASKED),
            ("saveKey", SAVE_KEY_BUTTON),
            ("removeKey", REMOVE_KEY_BUTTON),
            ("advanced", ADVANCED),
            ("address", ADDRESS),
            ("model", MODEL),
        ] {
            assert_eq!(labels[key].as_str(), Some(text), "{key}");
        }
        for case in cases("avatar-face", "disclosures") {
            let sends: Vec<String> = case["sends"]
                .as_array()
                .unwrap()
                .iter()
                .map(|sent| sent.as_str().unwrap().to_owned())
                .collect();
            assert_eq!(
                disclosure(
                    &sends,
                    case["license"].as_str().unwrap(),
                    case["commercialUse"].as_bool()
                ),
                case["text"].as_str().unwrap()
            );
        }
    }

    #[test]
    fn a_key_field_is_emptied_when_the_provider_in_use_changes() {
        let mut draft = FaceDraft::default();
        // The first time the field is drawn it belongs to the provider in use, and is empty.
        assert!(draft.key_field_changed_owner(Some("a")));
        assert!(!draft.key_field_changed_owner(Some("a")));
        assert!(draft.key_field_changed_owner(Some("b")));
        assert!(!draft.key_field_changed_owner(Some("b")));
    }
}
