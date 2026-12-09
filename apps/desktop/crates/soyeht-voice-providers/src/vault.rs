//! Where the device keeps the API keys of its voice providers. A key is the device's own: it is never
//! sent to the engine, never written to a setting, never logged and never shown again after it is
//! saved. On Windows and Linux a key is a file of its own in a folder only the person can read
//! (`soyeht_platform::fs`), as the device's other secrets are.

use soyeht_platform::fs::{WriteMode, ensure_private_dir, write_atomic};
use soyeht_platform::secret::{MAX_SECRET_BYTES, Secret};
use std::path::PathBuf;

/// Why a key could not be saved or read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyFailure {
    /// The key is empty, has a blank in it, or is not made of printable ASCII.
    InvalidKey,
    /// The provider's id cannot name a file.
    InvalidProvider,
    /// The folder or the file could not be made, read or written.
    Storage,
}

impl KeyFailure {
    pub fn kind(self) -> &'static str {
        match self {
            Self::InvalidKey => "invalid_key",
            Self::InvalidProvider => "invalid_provider",
            Self::Storage => "storage",
        }
    }
}

impl std::fmt::Display for KeyFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::InvalidKey => "The key cannot be empty or contain blanks.",
            Self::InvalidProvider => "The provider cannot be named in the key store.",
            Self::Storage => "Could not access the protected key.",
        })
    }
}

impl std::error::Error for KeyFailure {}

pub trait ProviderKeyVault: Send + Sync {
    /// The key saved for `provider`, or none when there is none.
    fn key(&self, provider: &str) -> Result<Option<Secret>, KeyFailure>;
    /// Saves `key` (trimmed of blanks around it) for `provider`, replacing the one there. A key that
    /// is empty, has a blank inside or is not printable ASCII is refused: `forget` removes one.
    fn save(&self, provider: &str, key: &str) -> Result<(), KeyFailure>;
    fn forget(&self, provider: &str) -> Result<(), KeyFailure>;
    /// The providers that have a key, for the sweep of keys that no provider owns. A vault that cannot
    /// list its keys says none.
    fn providers(&self) -> Result<Vec<String>, KeyFailure> {
        Ok(Vec::new())
    }
    /// Whether a key is saved for `provider`, which a screen asks without reading the key.
    fn has_key(&self, provider: &str) -> Result<bool, KeyFailure> {
        Ok(self
            .key(provider)?
            .is_some_and(|key| !key.expose().is_empty()))
    }
}

/// The key, trimmed, when it can be saved.
fn checked(key: &str) -> Result<&str, KeyFailure> {
    let trimmed = key.trim();
    if trimmed.is_empty() || !Secret::new(trimmed).is_usable() {
        return Err(KeyFailure::InvalidKey);
    }
    Ok(trimmed)
}

/// The store failed: said by the kind of the failure, never its message, which can carry a path.
fn storage(error: &dyn soyeht_platform::log::Failure) -> KeyFailure {
    soyeht_platform::log::failure("voice.key_store_failed", error);
    KeyFailure::Storage
}

pub struct FileKeyVault {
    folder: PathBuf,
}

impl FileKeyVault {
    pub fn new(folder: PathBuf) -> Self {
        Self { folder }
    }

    /// The file of `provider`: its id as the file's name, which is only letters, digits, dots,
    /// dashes and underscores, and never starts with a dot.
    fn path(&self, provider: &str) -> Result<PathBuf, KeyFailure> {
        let name_is_safe = !provider.is_empty()
            && !provider.starts_with('.')
            && provider
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
        if name_is_safe {
            Ok(self.folder.join(format!("{provider}.key")))
        } else {
            Err(KeyFailure::InvalidProvider)
        }
    }
}

impl ProviderKeyVault for FileKeyVault {
    fn key(&self, provider: &str) -> Result<Option<Secret>, KeyFailure> {
        let path = self.path(provider)?;
        // A key is short: a file larger than the bound a secret has is not one, and is not read.
        match std::fs::metadata(&path) {
            Ok(metadata) if metadata.len() > MAX_SECRET_BYTES as u64 => {
                soyeht_platform::log::event("voice.key_store_failed", &[("kind", "too_large")]);
                return Err(KeyFailure::Storage);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(storage(&error)),
            Ok(_) => {}
        }
        match std::fs::read_to_string(path) {
            Ok(text) => Ok(Some(Secret::new(text.trim()))),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(storage(&error)),
        }
    }

    fn providers(&self) -> Result<Vec<String>, KeyFailure> {
        let entries = match std::fs::read_dir(&self.folder) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(storage(&error)),
        };
        // An entry that cannot be read is not listed: the sweep forgets only what it sees.
        Ok(entries
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name();
                name.to_str()?.strip_suffix(".key").map(str::to_owned)
            })
            .collect())
    }

    fn save(&self, provider: &str, key: &str) -> Result<(), KeyFailure> {
        let key = checked(key)?;
        let path = self.path(provider)?;
        ensure_private_dir(&self.folder).map_err(|_| {
            soyeht_platform::log::event("voice.key_store_failed", &[("kind", "private_dir")]);
            KeyFailure::Storage
        })?;
        write_atomic(&path, key.as_bytes(), WriteMode::OwnerOnly).map_err(|error| storage(&error))
    }

    fn has_key(&self, provider: &str) -> Result<bool, KeyFailure> {
        match std::fs::metadata(self.path(provider)?) {
            Ok(metadata) => Ok(metadata.is_file() && metadata.len() > 0),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(storage(&error)),
        }
    }

    fn forget(&self, provider: &str) -> Result<(), KeyFailure> {
        match std::fs::remove_file(self.path(provider)?) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(storage(&error)),
        }
    }
}

#[cfg(test)]
pub(crate) mod memory {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    /// A vault that keeps its keys in memory and counts its reads.
    #[derive(Default)]
    pub(crate) struct MemoryKeyVault {
        keys: Mutex<HashMap<String, String>>,
        reads: std::sync::atomic::AtomicUsize,
    }

    impl MemoryKeyVault {
        pub(crate) fn with(provider: &str, key: &str) -> Self {
            let vault = Self::default();
            vault
                .keys
                .lock()
                .unwrap()
                .insert(provider.to_owned(), key.to_owned());
            vault
        }

        pub(crate) fn reads(&self) -> usize {
            self.reads.load(std::sync::atomic::Ordering::Relaxed)
        }
    }

    impl ProviderKeyVault for MemoryKeyVault {
        fn key(&self, provider: &str) -> Result<Option<Secret>, KeyFailure> {
            self.reads
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            Ok(self.keys.lock().unwrap().get(provider).map(Secret::new))
        }

        fn save(&self, provider: &str, key: &str) -> Result<(), KeyFailure> {
            self.keys
                .lock()
                .unwrap()
                .insert(provider.to_owned(), checked(key)?.to_owned());
            Ok(())
        }

        fn forget(&self, provider: &str) -> Result<(), KeyFailure> {
            self.keys.lock().unwrap().remove(provider);
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder for one test, removed when the test ends: the tests leave key files in it.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let folder =
                std::env::temp_dir().join(format!("soyeht-keys-{name}-{}", std::process::id()));
            drop(std::fs::remove_dir_all(&folder));
            Self(folder)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            drop(std::fs::remove_dir_all(&self.0));
        }
    }

    #[test]
    fn a_key_is_kept_trimmed_in_a_file_only_the_owner_reads_and_can_be_forgotten() {
        let folder = Folder::new("keep");
        let vault = FileKeyVault::new(folder.0.clone());
        assert!(vault.key("cloud.example").unwrap().is_none());
        vault.save("cloud.example", "  sk-test-1  ").unwrap();
        let key = vault.key("cloud.example").unwrap().unwrap();
        assert_eq!(key.expose(), "sk-test-1");
        assert!(!format!("{key:?}").contains("sk-test"));
        let path = vault.path("cloud.example").unwrap();
        let file = std::fs::File::open(&path).unwrap();
        assert!(soyeht_platform::fs::file_is_owner_only(&file).unwrap());
        vault.save("cloud.example", "sk-test-2").unwrap();
        assert_eq!(
            vault.key("cloud.example").unwrap().unwrap().expose(),
            "sk-test-2"
        );
        vault.forget("cloud.example").unwrap();
        vault.forget("cloud.example").unwrap();
        assert!(vault.key("cloud.example").unwrap().is_none());
    }

    #[test]
    fn a_key_that_cannot_be_sent_or_a_provider_that_cannot_name_a_file_is_refused() {
        let folder = Folder::new("refused");
        let vault = FileKeyVault::new(folder.0.clone());
        for key in ["", "   ", "two words", "caf\u{e9}", "a\"b", "a\nb"] {
            assert_eq!(
                vault.save("cloud.x", key),
                Err(KeyFailure::InvalidKey),
                "{key:?}"
            );
        }
        for provider in ["", ".hidden", "../x", "a/b", "a b"] {
            assert_eq!(
                vault.save(provider, "sk-1"),
                Err(KeyFailure::InvalidProvider),
                "{provider:?}"
            );
            assert_eq!(vault.key(provider), Err(KeyFailure::InvalidProvider));
        }
        assert!(!vault.folder.exists(), "nothing was written");
    }
}
