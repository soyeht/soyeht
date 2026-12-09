//! The cloud providers the person added on this device, and the form that adds one (ADR 0166 section 5):
//! the rules of the Apple clients' `CloudSpeechStore` and `CloudSpeechForm`, over a file. The address, the
//! models and the voices are kept in `cloud-providers.json`, read and written as the Apple clients' own
//! list (their `Codable` shape); the key is never in it: it goes to the vault first and stays there, under
//! the provider's id. Nothing here is a log line that carries a key, an address or a message.
//!
//! An entry of the saved list that this version cannot read is kept as it is and written back with the
//! rest, so a list is never cut short by the next change and no key is left without its entry; a file that
//! is not a list at all is never written over.

use super::config::{CloudSpeechConfiguration, default_languages};
use crate::vault::{KeyFailure, ProviderKeyVault};
use serde_json::Value;
use soyeht_platform::fs::{WriteMode, ensure_private_dir, write_atomic};
use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const NO_NAME: &str = "Give the provider a name.";
const NO_KEY: &str = "Paste the provider's API key.";
const LOCKED: &str = "The saved cloud providers could not be read, so nothing was changed.";
const UNREADABLE_FILE: &str =
    "The saved cloud providers could not be read, so they are left as they are.";
const NOT_SAVED: &str = "The cloud providers could not be saved.";

/// What the person types to add a provider. The key lives here only until `CloudProviderStore::add`
/// moves it into the vault; the form is dropped after that.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CloudSpeechForm {
    pub name: String,
    pub address: String,
    /// The model that transcribes; empty when the provider does not.
    pub hearing_model: String,
    /// The model that speaks; empty when the provider does not.
    pub speech_model: String,
    /// The voices the provider speaks with, separated by commas or lines.
    pub voices: String,
    pub requires_key: bool,
    pub key: String,
}

fn trimmed(text: &str) -> Option<String> {
    let value = text.trim();
    (!value.is_empty()).then(|| value.to_owned())
}

impl CloudSpeechForm {
    /// A form for a provider that needs a key, which is what most do.
    pub fn new() -> Self {
        Self {
            requires_key: true,
            ..Self::default()
        }
    }

    fn voice_list(&self) -> Vec<String> {
        let mut seen: Vec<String> = Vec::new();
        for voice in self
            .voices
            .split([',', '\n', '\r'])
            .map(str::trim)
            .filter(|voice| !voice.is_empty())
        {
            if !seen.iter().any(|known| known == voice) {
                seen.push(voice.to_owned());
            }
        }
        seen
    }

    /// The configuration this form describes under `id`, or why it cannot be one. The address and the
    /// models are checked by the configuration itself (`problem`), so the rules are the ones a request
    /// is held to; the key is checked here, as the vault will.
    fn configuration(&self, id: &str) -> Result<CloudSpeechConfiguration, String> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err(NO_NAME.to_owned());
        }
        let configuration = CloudSpeechConfiguration {
            id: id.to_owned(),
            name: name.to_owned(),
            base_url: self.address.trim().to_owned(),
            transcription_model: trimmed(&self.hearing_model),
            speech_model: trimmed(&self.speech_model),
            voices: self.voice_list(),
            languages: default_languages(),
            requires_key: self.requires_key,
            terms_url: None,
        };
        if let Some(problem) = configuration.problem() {
            return Err(problem.to_owned());
        }
        if self.requires_key {
            if self.key.is_empty() {
                return Err(NO_KEY.to_owned());
            }
            if self.key.trim().is_empty() || self.key.trim().chars().any(char::is_whitespace) {
                return Err(KeyFailure::InvalidKey.to_string());
            }
        }
        Ok(configuration)
    }
}

/// "My Provider!" becomes `my-provider`: readable in the vault, never empty.
fn slug(name: &str) -> String {
    let lower = name.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    let slug = words.join("-");
    if slug.is_empty() {
        "provider".to_owned()
    } else {
        slug.chars().take(24).collect()
    }
}

/// Six lowercase hexadecimal digits that differ from one call to the next.
fn suffix() -> String {
    let random = RandomState::new().build_hasher().finish();
    format!("{:06x}", random & 0x00ff_ffff)
}

/// The providers kept on this device.
pub struct CloudProviderStore {
    path: PathBuf,
    vault: Arc<dyn ProviderKeyVault>,
    configurations: Vec<CloudSpeechConfiguration>,
    /// Saved entries this version could not read, written back with the rest.
    unreadable: Vec<Value>,
    /// The saved file is not a list: nothing is written over it.
    locked: bool,
    /// Why the reading of the saved providers failed, for the screen to show.
    failure: Option<String>,
}

impl CloudProviderStore {
    /// The providers saved in the file at `path`, and the vault their keys are in. No file is no
    /// providers.
    pub fn open(path: &Path, vault: Arc<dyn ProviderKeyVault>) -> Self {
        let mut store = Self {
            path: path.to_path_buf(),
            vault,
            configurations: Vec::new(),
            unreadable: Vec::new(),
            locked: false,
            failure: None,
        };
        store.load();
        store
    }

    pub fn configurations(&self) -> &[CloudSpeechConfiguration] {
        &self.configurations
    }

    /// Why the saved providers could not all be read, until the next change that works.
    pub fn failure(&self) -> Option<&str> {
        self.failure.as_deref()
    }

    /// Whether a key is saved for the provider: the vault answers from the file's existence, and the key
    /// is not read.
    pub fn has_key(&self, id: &str) -> bool {
        self.vault.has_key(id).unwrap_or(false)
    }

    fn load(&mut self) {
        let bytes = match std::fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
            Err(error) => {
                soyeht_platform::log::failure("voice.cloud_providers_unreadable", &error);
                self.locked = true;
                self.failure = Some(UNREADABLE_FILE.to_owned());
                return;
            }
        };
        let Ok(Value::Array(entries)) = serde_json::from_slice::<Value>(&bytes) else {
            soyeht_platform::log::event(
                "voice.cloud_providers_unreadable",
                &[("kind", "not_a_list")],
            );
            self.locked = true;
            self.failure = Some(UNREADABLE_FILE.to_owned());
            return;
        };
        for entry in entries {
            if let Ok(configuration) =
                serde_json::from_value::<CloudSpeechConfiguration>(entry.clone())
            {
                self.configurations.push(configuration);
            } else {
                // Kept as it is and written back with the rest; the screen says how many there are.
                self.unreadable.push(entry);
            }
        }
        if !self.unreadable.is_empty() {
            self.failure = Some(format!(
                "{} saved cloud provider(s) could not be read and are kept as they are.",
                self.unreadable.len()
            ));
        }
    }

    fn persist(&self) -> Result<(), String> {
        if self.locked {
            return Err(LOCKED.to_owned());
        }
        let mut list = self
            .configurations
            .iter()
            .map(serde_json::to_value)
            .collect::<Result<Vec<Value>, _>>()
            .map_err(|_| NOT_SAVED.to_owned())?;
        list.extend(self.unreadable.iter().cloned());
        let bytes = serde_json::to_vec_pretty(&list).map_err(|_| NOT_SAVED.to_owned())?;
        if let Some(folder) = self.path.parent() {
            ensure_private_dir(folder).map_err(|_| {
                soyeht_platform::log::event(
                    "voice.cloud_providers_not_saved",
                    &[("kind", "private_dir")],
                );
                NOT_SAVED.to_owned()
            })?;
        }
        write_atomic(&self.path, &bytes, WriteMode::OwnerOnly).map_err(|error| {
            soyeht_platform::log::failure("voice.cloud_providers_not_saved", &error);
            NOT_SAVED.to_owned()
        })
    }

    /// Keeps a new provider: its key goes to the vault first, then the rest to the file. Returns the
    /// new provider's id, or why nothing was kept.
    pub fn add(&mut self, form: &CloudSpeechForm) -> Result<String, String> {
        let id = loop {
            let id = format!("cloud.{}-{}", slug(&form.name), suffix());
            if self.configurations.iter().all(|known| known.id != id) {
                break id;
            }
        };
        let configuration = form.configuration(&id)?;
        if configuration.requires_key {
            self.vault
                .save(&id, &form.key)
                .map_err(|error| error.to_string())?;
        }
        self.configurations.push(configuration);
        if let Err(problem) = self.persist() {
            self.configurations.retain(|known| known.id != id);
            // The key of a provider that was not kept goes too; a failure of that is in the log.
            if let Err(error) = self.vault.forget(&id) {
                soyeht_platform::log::event(
                    "voice.cloud_key_forget_failed",
                    &[("kind", error.kind())],
                );
            }
            return Err(problem);
        }
        self.failure = None;
        Ok(id)
    }

    /// Drops a provider and its key.
    pub fn remove(&mut self, id: &str) -> Result<(), String> {
        self.vault.forget(id).map_err(|error| error.to_string())?;
        self.configurations.retain(|known| known.id != id);
        self.persist()?;
        self.failure = None;
        Ok(())
    }

    /// Saves a key for a provider that is kept, replacing the one there.
    pub fn set_key(&mut self, id: &str, key: &str) -> Result<(), String> {
        if self.configurations.iter().all(|known| known.id != id) {
            return Err(NOT_SAVED.to_owned());
        }
        if key.is_empty() {
            return Err(NO_KEY.to_owned());
        }
        self.vault.save(id, key).map_err(|error| error.to_string())
    }

    /// Forgets the key of a provider that is kept; the provider stays, and is not used until it has a
    /// key again.
    pub fn clear_key(&mut self, id: &str) -> Result<(), String> {
        self.vault.forget(id).map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::memory::MemoryKeyVault;

    fn path(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("soyeht-cloud-store-{name}-{}", std::process::id()));
        drop(std::fs::remove_dir_all(&folder));
        folder.join("cloud-providers.json")
    }

    fn form() -> CloudSpeechForm {
        CloudSpeechForm {
            name: "My Provider!".to_owned(),
            address: "https://speech.example.com/v1".to_owned(),
            hearing_model: "listen-1".to_owned(),
            speech_model: "speak-1".to_owned(),
            voices: "river, stone\nriver".to_owned(),
            requires_key: true,
            key: "  sk-test-1  ".to_owned(),
        }
    }

    fn store(name: &str) -> (CloudProviderStore, Arc<MemoryKeyVault>, PathBuf) {
        let path = path(name);
        let vault = Arc::new(MemoryKeyVault::default());
        (CloudProviderStore::open(&path, vault.clone()), vault, path)
    }

    #[test]
    fn a_provider_is_kept_with_its_key_in_the_vault_and_never_in_the_file() {
        let (mut store, vault, path) = store("add");
        let id = store.add(&form()).unwrap();
        assert!(id.starts_with("cloud.my-provider-") && id.len() == "cloud.my-provider-".len() + 6);
        assert_eq!(store.configurations()[0].voices, ["river", "stone"]);
        assert!(store.has_key(&id));
        assert_eq!(vault.key(&id).unwrap().unwrap().expose(), "sk-test-1");
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(!saved.contains("sk-test") && saved.contains("speech.example.com"));
        // It reads back as it was kept.
        let again = CloudProviderStore::open(&path, vault);
        assert_eq!(again.configurations(), store.configurations());
        assert!(again.failure().is_none());
    }

    #[test]
    fn what_the_form_cannot_make_is_refused_with_a_sentence_and_nothing_is_kept() {
        let (mut store, vault, path) = store("refuse");
        for (change, said) in [
            (
                CloudSpeechForm {
                    name: "  ".to_owned(),
                    ..form()
                },
                NO_NAME,
            ),
            (
                CloudSpeechForm {
                    key: String::new(),
                    ..form()
                },
                NO_KEY,
            ),
            (
                CloudSpeechForm {
                    key: "sk test".to_owned(),
                    ..form()
                },
                "The key cannot be empty or contain blanks.",
            ),
            (
                CloudSpeechForm {
                    address: "http://speech.example.com/v1".to_owned(),
                    ..form()
                },
                "The address must use https, unless the server runs on this computer or takes no key.",
            ),
            (
                CloudSpeechForm {
                    address: "https://user:pw@speech.example.com/v1".to_owned(),
                    ..form()
                },
                "The address cannot hold a user name or a password. Put the key in the key field.",
            ),
        ] {
            assert_eq!(store.add(&change), Err(said.to_owned()), "{said}");
        }
        assert!(store.configurations().is_empty() && !path.exists());
        assert!(vault.key("cloud.my-provider").unwrap().is_none());
        // A server on this computer takes no key, and is kept without one.
        let local = CloudSpeechForm {
            address: "http://localhost:8880/v1".to_owned(),
            requires_key: false,
            key: String::new(),
            ..form()
        };
        let id = store.add(&local).unwrap();
        assert!(!store.has_key(&id));
    }

    #[test]
    fn a_key_is_set_cleared_and_dropped_with_the_provider() {
        let (mut store, vault, _) = store("keys");
        let id = store.add(&form()).unwrap();
        store.clear_key(&id).unwrap();
        assert!(!store.has_key(&id) && vault.key(&id).unwrap().is_none());
        assert_eq!(store.set_key(&id, ""), Err(NO_KEY.to_owned()));
        assert_eq!(
            store.set_key(&id, "sk test"),
            Err("The key cannot be empty or contain blanks.".to_owned())
        );
        store.set_key(&id, "sk-test-2").unwrap();
        assert_eq!(vault.key(&id).unwrap().unwrap().expose(), "sk-test-2");
        assert!(store.set_key("cloud.nobody", "sk-test-3").is_err());
        store.remove(&id).unwrap();
        assert!(store.configurations().is_empty() && vault.key(&id).unwrap().is_none());
    }

    #[test]
    fn an_entry_this_version_cannot_read_is_kept_and_a_file_that_is_no_list_is_never_written_over()
    {
        let (mut store, vault, path) = store("unreadable");
        store.add(&form()).unwrap();
        // Another version's entry, with a shape this one does not know.
        let mut list: Vec<Value> = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        list.push(serde_json::json!({"id": "cloud.future", "kind": "something else"}));
        std::fs::write(&path, serde_json::to_vec(&list).unwrap()).unwrap();
        let mut reopened = CloudProviderStore::open(&path, vault.clone());
        assert_eq!(reopened.configurations().len(), 1);
        assert!(
            reopened
                .failure()
                .unwrap()
                .starts_with("1 saved cloud provider(s)")
        );
        reopened
            .add(&CloudSpeechForm {
                name: "Second".to_owned(),
                ..form()
            })
            .unwrap();
        let written: Vec<Value> = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(written.len(), 3);
        assert!(written.iter().any(|entry| entry["id"] == "cloud.future"));
        // Not a list at all: the screen is told, and nothing is changed.
        std::fs::write(&path, b"{\"not\": \"a list\"}").unwrap();
        let mut locked = CloudProviderStore::open(&path, vault);
        assert_eq!(locked.failure(), Some(UNREADABLE_FILE));
        assert_eq!(locked.add(&form()), Err(LOCKED.to_owned()));
        assert_eq!(std::fs::read(&path).unwrap(), b"{\"not\": \"a list\"}");
    }

    #[test]
    fn the_file_and_its_folder_are_for_the_owner_alone() {
        let (mut store, _, path) = store("owner");
        store.add(&form()).unwrap();
        let file = std::fs::File::open(&path).unwrap();
        assert!(soyeht_platform::fs::file_is_owner_only(&file).unwrap());
    }

    #[test]
    fn a_slug_is_readable_and_never_empty() {
        assert_eq!(slug("My Provider!"), "my-provider");
        assert_eq!(slug("!!!"), "provider");
        assert_eq!(slug(&"a".repeat(40)).len(), 24);
    }
}
