//! The cloud providers the person added on this device, and the form that adds one (ADR 0166 section 5):
//! the rules of the Apple clients' `CloudSpeechStore` and `CloudSpeechForm`, over a file. The address, the
//! models and the voices are kept in `cloud-providers.json`, read and written as the Apple clients' own
//! list (their `Codable` shape); the key is never in it: it goes to the vault first and stays there, under
//! the provider's id. Nothing here is a log line that carries a key, an address or a message.
//!
//! An entry of the saved list that this version cannot read is kept as it is and written back with the
//! rest, and so are the fields it does not know in an entry it can read, so a list is never cut short by
//! the next change and no key is left without its entry; a file that is not a list at all is never written
//! over. The list is read again inside every change, so another program's change between two of ours is
//! not written over, and a key that no entry owns (a crash between the key and the list, or a list cut
//! short elsewhere) is forgotten when the list is opened.
//!
//! The rules are held by the cases of `contracts/vectors/voice-providers.json` that the Apple clients pass.

use super::config::{CloudSpeechConfiguration, FIELDS, default_languages};
use crate::vault::{KeyFailure, ProviderKeyVault};
use serde_json::{Map, Value};
use soyeht_platform::fs::{
    FileLock, OpenOptionsPrivateExt as _, WriteMode, ensure_private_dir, try_lock_file,
    write_atomic,
};
use std::collections::{HashSet, hash_map::RandomState};
use std::fmt;
use std::fs::{File, OpenOptions};
use std::hash::{BuildHasher, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const NO_NAME: &str = "Give the provider a name.";
const NO_KEY: &str = "Paste the provider's API key.";
const LOCKED: &str = "The saved cloud providers could not be read, so nothing was changed.";
const UNREADABLE_FILE: &str =
    "The saved cloud providers could not be read, so they are left as they are.";
const NOT_SAVED: &str = "The cloud providers could not be saved.";
/// A list is a few lines per provider: a file larger than this is not one, and is not read.
const MAXIMUM_LIST_BYTES: u64 = 1 << 20;
/// The longest an id's readable part is.
const SLUG_LENGTH: usize = 24;
/// Every id of a cloud provider starts with this, so a key file that does not is not ours to sweep.
const ID_PREFIX: &str = "cloud.";

/// What the person types to add a provider. The key lives here only until `CloudProviderStore::add`
/// moves it into the vault; the form is dropped after that.
#[derive(Clone, Default, PartialEq, Eq)]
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

/// Everything but the key, which a log line or an assertion must never show.
impl fmt::Debug for CloudSpeechForm {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CloudSpeechForm")
            .field("name", &self.name)
            .field("address", &self.address)
            .field("hearing_model", &self.hearing_model)
            .field("speech_model", &self.speech_model)
            .field("voices", &self.voices)
            .field("requires_key", &self.requires_key)
            .field("key", &"<redacted>")
            .finish()
    }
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

    /// The voices the text names: separated by commas or lines, trimmed, each once, in order.
    pub fn voice_list(&self) -> Vec<String> {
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
    pub fn configuration(&self, id: &str) -> Result<CloudSpeechConfiguration, String> {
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

/// "My Provider!" becomes `my-provider`: readable in the vault, which names a file by it, so only ASCII
/// letters and digits are kept (each other character, whatever its script, is a separator), and never
/// empty. The rule is the Apple clients' too.
pub fn slug(name: &str) -> String {
    let mut words: Vec<String> = vec![String::new()];
    for character in name.chars() {
        if character.is_ascii_alphanumeric() {
            if let Some(word) = words.last_mut() {
                word.push(character.to_ascii_lowercase());
            }
        } else if words.last().is_some_and(|word| !word.is_empty()) {
            words.push(String::new());
        }
    }
    let joined = words
        .iter()
        .filter(|word| !word.is_empty())
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join("-");
    if joined.is_empty() {
        "provider".to_owned()
    } else {
        // Cut at the length, and never left ending on the separator the cut fell after.
        let cut: String = joined.chars().take(SLUG_LENGTH).collect();
        cut.trim_end_matches('-').to_owned()
    }
}

/// Six lowercase hexadecimal digits that differ from one call to the next.
fn suffix() -> String {
    let random = RandomState::new().build_hasher().finish();
    format!("{:06x}", random & 0x00ff_ffff)
}

/// How long a change waits for another program's change to end, in all: a change is a few small files, so
/// longer than this is a program that hangs, and the person is told the list was not saved.
const LOCK_WAIT: Duration = Duration::from_secs(3);
/// How often a waiting change tries the lock again.
const LOCK_RETRY: Duration = Duration::from_millis(25);

/// Tries the lock of a file once: the platform's, or another in a test.
type TryLock = fn(&File) -> std::io::Result<FileLock>;

/// The lock that serialises the programs sharing one list: held across a change (the key and then the list,
/// which another program must not see between) and across the reading and the sweep that opens the list. It
/// is a file beside the list, locked by the system, which lets go of it when the holder ends, crashed or not.
/// A file system that has no locks gives no lock and no failure: the programs then go unserialised, as they
/// did before the lock, and so nothing is swept (a key that is not yet in a list cannot be told from one
/// that no list owns).
struct ListLock(Option<File>);

/// Why a lock was not taken.
enum NotLocked {
    /// Another program held it for the whole wait.
    Busy,
    /// The list's folder or its lock file could not be opened or locked; the log has the kind.
    Failed,
}

impl ListLock {
    /// Takes the lock, waiting up to `wait` for the program that holds it (none: one try).
    fn take(list: &Path, wait: Duration, try_lock: TryLock) -> Result<Self, NotLocked> {
        let failed = |kind: &'static str| {
            soyeht_platform::log::event("voice.cloud_providers_not_locked", &[("kind", kind)]);
            NotLocked::Failed
        };
        // `failure_with` adds the io kind as `kind`, so the step is a field of its own.
        let failed_with = |step: &'static str, error: &std::io::Error| {
            soyeht_platform::log::failure_with(
                "voice.cloud_providers_not_locked",
                &[("step", step)],
                error,
            );
            NotLocked::Failed
        };
        if let Some(folder) = list.parent() {
            ensure_private_dir(folder).map_err(|_| failed("private_dir"))?;
        }
        let file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .owner_only()
            .open_no_follow(&list.with_extension("lock"))
            .map_err(|error| failed_with("open", &error))?;
        let deadline = Instant::now() + wait;
        loop {
            match try_lock(&file) {
                Ok(FileLock::Taken) => return Ok(Self(Some(file))),
                Ok(FileLock::Unsupported) => {
                    soyeht_platform::log::event(
                        "voice.cloud_providers_not_locked",
                        &[("kind", "unsupported")],
                    );
                    return Ok(Self(None));
                }
                Ok(FileLock::Held) if Instant::now() >= deadline => return Err(NotLocked::Busy),
                Ok(FileLock::Held) => std::thread::sleep(LOCK_RETRY),
                Err(error) => return Err(failed_with("lock", &error)),
            }
        }
    }

    /// Whether a lock is really held: with none (a file system that has no locks) nothing may be swept.
    fn is_held(&self) -> bool {
        self.0.is_some()
    }
}

/// One saved provider, with the fields of its entry that this version does not know.
struct Saved {
    configuration: CloudSpeechConfiguration,
    extra: Map<String, Value>,
}

/// What reading the file found.
struct Read {
    saved: Vec<Saved>,
    /// Entries this version could not read, written back with the rest.
    unreadable: Vec<Value>,
    /// The file is not a list: nothing is written over it.
    locked: bool,
    failure: Option<String>,
}

/// The saved list in the file at `path`: no file is no providers.
fn read_list(path: &Path) -> Read {
    let mut read = Read {
        saved: Vec::new(),
        unreadable: Vec::new(),
        locked: false,
        failure: None,
    };
    let lock = |read: &mut Read, kind: &'static str| {
        soyeht_platform::log::event("voice.cloud_providers_unreadable", &[("kind", kind)]);
        read.locked = true;
        read.failure = Some(UNREADABLE_FILE.to_owned());
    };
    match std::fs::metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return read,
        Err(error) => {
            soyeht_platform::log::failure("voice.cloud_providers_unreadable", &error);
            read.locked = true;
            read.failure = Some(UNREADABLE_FILE.to_owned());
            return read;
        }
        Ok(metadata) if metadata.len() > MAXIMUM_LIST_BYTES => {
            lock(&mut read, "too_large");
            return read;
        }
        Ok(_) => {}
    }
    let Ok(bytes) = std::fs::read(path) else {
        lock(&mut read, "read");
        return read;
    };
    let Ok(Value::Array(entries)) = serde_json::from_slice::<Value>(&bytes) else {
        lock(&mut read, "not_a_list");
        return read;
    };
    for entry in entries {
        if let Ok(configuration) = serde_json::from_value::<CloudSpeechConfiguration>(entry.clone())
        {
            let extra = entry
                .as_object()
                .map(|object| {
                    object
                        .iter()
                        .filter(|(name, _)| !FIELDS.contains(&name.as_str()))
                        .map(|(name, value)| (name.clone(), value.clone()))
                        .collect()
                })
                .unwrap_or_default();
            read.saved.push(Saved {
                configuration,
                extra,
            });
        } else {
            // Kept as it is and written back with the rest; the screen says how many there are.
            read.unreadable.push(entry);
        }
    }
    if !read.unreadable.is_empty() {
        read.failure = Some(format!(
            "{} saved cloud provider(s) could not be read and are kept as they are.",
            read.unreadable.len()
        ));
    }
    read
}

/// The providers kept on this device.
pub struct CloudProviderStore {
    path: PathBuf,
    vault: Arc<dyn ProviderKeyVault>,
    saved: Vec<Saved>,
    /// Saved entries this version could not read, written back with the rest.
    unreadable: Vec<Value>,
    /// The saved file is not a list: nothing is written over it.
    locked: bool,
    /// Why the reading of the saved providers or the last change failed, for the screen to show.
    failure: Option<String>,
    /// How a change waits for another program's, and how it tries the lock (the system's, but for a test).
    wait: Duration,
    try_lock: TryLock,
}

impl CloudProviderStore {
    /// The providers saved in the file at `path`, and the vault their keys are in. No file is no
    /// providers. A key that no provider owns is forgotten.
    pub fn open(path: &Path, vault: Arc<dyn ProviderKeyVault>) -> Self {
        Self::open_with(path, vault, LOCK_WAIT, try_lock_file)
    }

    fn open_with(
        path: &Path,
        vault: Arc<dyn ProviderKeyVault>,
        wait: Duration,
        try_lock: TryLock,
    ) -> Self {
        let mut store = Self {
            path: path.to_path_buf(),
            vault,
            saved: Vec::new(),
            unreadable: Vec::new(),
            locked: false,
            failure: None,
            wait,
            try_lock,
        };
        // A person who never added a provider has no list and no key: nothing is read or swept, and the
        // folder and the lock file are not made at launch.
        let no_list = matches!(
            std::fs::metadata(path),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound
        );
        if no_list && store.vault.providers().is_ok_and(|held| held.is_empty()) {
            return store;
        }
        // Under the lock, so a change another program is in the middle of (its key written, its list
        // not yet) is not read as a key that no entry owns. This runs on the window's thread at the
        // start, so it tries once: a lock that is held means nothing is swept now.
        let held = ListLock::take(path, Duration::ZERO, try_lock);
        store.reload();
        if held.as_ref().is_ok_and(ListLock::is_held) {
            store.sweep();
        }
        store
    }

    pub fn configurations(&self) -> Vec<CloudSpeechConfiguration> {
        self.saved
            .iter()
            .map(|saved| saved.configuration.clone())
            .collect()
    }

    /// Why the saved providers could not all be read, until the next change that works.
    pub fn failure(&self) -> Option<&str> {
        self.failure.as_deref()
    }

    fn reload(&mut self) {
        let read = read_list(&self.path);
        self.saved = read.saved;
        self.unreadable = read.unreadable;
        self.locked = read.locked;
        self.failure = read.failure;
    }

    /// Forgets the keys of `cloud.` providers that no entry, readable or not, names.
    fn sweep(&mut self) {
        if self.locked {
            return;
        }
        let Ok(held) = self.vault.providers() else {
            return;
        };
        let owned: HashSet<&str> = self
            .saved
            .iter()
            .map(|saved| saved.configuration.id.as_str())
            .chain(
                self.unreadable
                    .iter()
                    .filter_map(|entry| entry.get("id").and_then(Value::as_str)),
            )
            .collect();
        for provider in held {
            if provider.starts_with(ID_PREFIX)
                && !owned.contains(provider.as_str())
                && let Err(error) = self.vault.forget(&provider)
            {
                soyeht_platform::log::event(
                    "voice.cloud_key_sweep_failed",
                    &[("kind", error.kind())],
                );
            }
        }
    }

    /// Which providers have a key, asked of the vault without reading a key. A vault that cannot answer
    /// makes the failure the screen shows.
    pub fn keys_present(&mut self) -> HashSet<String> {
        let mut present = HashSet::new();
        for saved in &self.saved {
            let configuration = &saved.configuration;
            if !configuration.requires_key {
                continue;
            }
            match self.vault.has_key(&configuration.id) {
                Ok(true) => {
                    present.insert(configuration.id.clone());
                }
                Ok(false) => {}
                Err(error) => self.failure = Some(error.to_string()),
            }
        }
        present
    }

    fn persist(&self) -> Result<(), String> {
        if self.locked {
            return Err(LOCKED.to_owned());
        }
        let mut list = Vec::new();
        for saved in &self.saved {
            let Ok(Value::Object(mut entry)) = serde_json::to_value(&saved.configuration) else {
                return Err(NOT_SAVED.to_owned());
            };
            for (name, value) in &saved.extra {
                entry.entry(name.clone()).or_insert_with(|| value.clone());
            }
            list.push(Value::Object(entry));
        }
        list.extend(self.unreadable.iter().cloned());
        let bytes = serde_json::to_vec_pretty(&list).map_err(|_| NOT_SAVED.to_owned())?;
        let not_saved = |kind: &'static str| {
            soyeht_platform::log::event("voice.cloud_providers_not_saved", &[("kind", kind)]);
            NOT_SAVED.to_owned()
        };
        if let Some(folder) = self.path.parent() {
            ensure_private_dir(folder).map_err(|_| not_saved("private_dir"))?;
        }
        write_atomic(&self.path, &bytes, WriteMode::OwnerOnly).map_err(|_| not_saved("write"))
    }

    /// The list as the file holds it now, ready to be changed; a list that cannot be written over says
    /// so before anything is changed.
    fn begin(&mut self) -> Result<ListLock, String> {
        let held = ListLock::take(&self.path, self.wait, self.try_lock).map_err(|why| {
            if matches!(why, NotLocked::Busy) {
                soyeht_platform::log::event(
                    "voice.cloud_providers_not_locked",
                    &[("kind", "busy")],
                );
            }
            NOT_SAVED.to_owned()
        })?;
        self.reload();
        if self.locked {
            return Err(LOCKED.to_owned());
        }
        Ok(held)
    }

    /// Keeps a new provider: its key goes to the vault first, then the rest to the file. Returns the
    /// new provider's id, or why nothing was kept.
    pub fn add(&mut self, form: &CloudSpeechForm) -> Result<String, String> {
        let _held = self.begin()?;
        let id = loop {
            let id = format!("{ID_PREFIX}{}-{}", slug(&form.name), suffix());
            if self.saved.iter().all(|known| known.configuration.id != id) {
                break id;
            }
        };
        let configuration = form.configuration(&id)?;
        if configuration.requires_key {
            self.vault
                .save(&id, &form.key)
                .map_err(|error| error.to_string())?;
        }
        self.saved.push(Saved {
            configuration,
            extra: Map::new(),
        });
        if let Err(problem) = self.persist() {
            self.saved.pop();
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

    /// Drops a provider and its key: the list first, so a failure to write it leaves the provider as it
    /// was, and then the key (one left behind is forgotten when the list is next opened).
    pub fn remove(&mut self, id: &str) -> Result<(), String> {
        let _held = self.begin()?;
        let Some(at) = self
            .saved
            .iter()
            .position(|saved| saved.configuration.id == id)
        else {
            return Ok(());
        };
        let removed = self.saved.remove(at);
        if let Err(problem) = self.persist() {
            self.saved.insert(at, removed);
            return Err(problem);
        }
        self.failure = None;
        // An id the vault cannot name has no key to forget.
        match self.vault.forget(id) {
            Ok(()) | Err(KeyFailure::InvalidProvider) => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }

    /// Saves a key for a provider that is kept, replacing the one there.
    pub fn set_key(&mut self, id: &str, key: &str) -> Result<(), String> {
        let _held = self.begin()?;
        if self.saved.iter().all(|known| known.configuration.id != id) {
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
mod tests;
