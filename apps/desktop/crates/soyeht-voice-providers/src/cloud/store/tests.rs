use super::*;
use crate::vault::{FileKeyVault, memory::MemoryKeyVault};

/// A folder for one test, removed when the test ends: it holds fake key files. Its name is its own
/// (the process, a count and the clock), so a program of another run, which may share the process id in
/// a container, never holds the lock file of this one.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        static MADE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let made = MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let clock = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos());
        let folder = std::env::temp_dir().join(format!(
            "soyeht-cloud-store-{name}-{}-{made}-{clock}",
            std::process::id()
        ));
        drop(std::fs::remove_dir_all(&folder));
        Self(folder)
    }

    fn list(&self) -> PathBuf {
        self.0.join("cloud-providers.json")
    }

    fn vault(&self) -> Arc<FileKeyVault> {
        Arc::new(FileKeyVault::new(self.0.join("keys")))
    }

    /// The vault and the store over it.
    fn store(&self) -> (Arc<FileKeyVault>, CloudProviderStore) {
        let vault = self.vault();
        let store = CloudProviderStore::open(&self.list(), vault.clone());
        (vault, store)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        drop(std::fs::remove_dir_all(&self.0));
    }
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

fn key_of(vault: &FileKeyVault, id: &str) -> Option<String> {
    vault
        .key(id)
        .unwrap()
        .map(|secret| secret.expose().to_owned())
}

#[test]
fn a_provider_is_kept_with_its_key_in_the_vault_and_never_in_the_file() {
    let scratch = Scratch::new("add");
    let (vault, mut store) = scratch.store();
    let id = store.add(&form()).unwrap();
    assert!(id.starts_with("cloud.my-provider-") && id.len() == "cloud.my-provider-".len() + 6);
    assert_eq!(store.configurations()[0].voices, ["river", "stone"]);
    assert_eq!(key_of(&vault, &id).as_deref(), Some("sk-test-1"));
    let saved = std::fs::read_to_string(scratch.list()).unwrap();
    assert!(!saved.contains("sk-test") && saved.contains("speech.example.com"));
    // It reads back as it was kept.
    let again = CloudProviderStore::open(&scratch.list(), vault);
    assert_eq!(again.configurations(), store.configurations());
    assert!(again.failure().is_none());
}

#[test]
fn a_name_in_any_script_makes_an_id_the_key_store_accepts() {
    let scratch = Scratch::new("scripts");
    let (vault, mut store) = scratch.store();
    for (name, readable) in [
        ("Transcri\u{e7}\u{e3}o", "transcri-o"),
        ("\u{97f3}\u{58f0}", "provider"),
        ("\u{c1}udio local", "udio-local"),
    ] {
        let keyed = CloudSpeechForm {
            name: name.to_owned(),
            ..form()
        };
        let keyless = CloudSpeechForm {
            requires_key: false,
            key: String::new(),
            address: "http://localhost:8880/v1".to_owned(),
            ..keyed.clone()
        };
        for form in [keyed, keyless] {
            let id = store.add(&form).unwrap();
            assert!(id.starts_with(&format!("cloud.{readable}-")), "{id}");
            // Every one can be removed again, with its key.
            store.remove(&id).unwrap();
            assert!(key_of(&vault, &id).is_none());
        }
    }
    assert!(store.configurations().is_empty());
}

#[test]
fn what_the_form_cannot_make_is_refused_with_a_sentence_and_nothing_is_kept() {
    let scratch = Scratch::new("refuse");
    let (vault, mut store) = scratch.store();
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
    assert!(store.configurations().is_empty() && !scratch.list().exists());
    assert!(vault.providers().unwrap().is_empty());
    // A server on this computer takes no key, and is kept without one.
    let local = CloudSpeechForm {
        address: "http://localhost:8880/v1".to_owned(),
        requires_key: false,
        key: String::new(),
        ..form()
    };
    let id = store.add(&local).unwrap();
    assert!(!store.keys_present().contains(&id));
}

#[test]
fn a_key_is_set_cleared_and_dropped_with_the_provider() {
    let scratch = Scratch::new("keys");
    let (vault, mut store) = scratch.store();
    let id = store.add(&form()).unwrap();
    assert!(store.keys_present().contains(&id));
    store.clear_key(&id).unwrap();
    assert!(!store.keys_present().contains(&id) && key_of(&vault, &id).is_none());
    assert_eq!(store.set_key(&id, ""), Err(NO_KEY.to_owned()));
    assert_eq!(
        store.set_key(&id, "sk test"),
        Err("The key cannot be empty or contain blanks.".to_owned())
    );
    store.set_key(&id, "sk-test-2").unwrap();
    assert_eq!(key_of(&vault, &id).as_deref(), Some("sk-test-2"));
    assert!(store.set_key("cloud.nobody", "sk-test-3").is_err());
    store.remove(&id).unwrap();
    assert!(store.configurations().is_empty() && key_of(&vault, &id).is_none());
}

#[test]
fn an_entry_this_version_cannot_read_and_the_fields_it_does_not_know_are_kept() {
    let scratch = Scratch::new("unreadable");
    let (vault, mut store) = scratch.store();
    let id = store.add(&form()).unwrap();
    // Another version's entry, and a field of another version on an entry this one reads.
    let mut list: Vec<Value> =
        serde_json::from_slice(&std::fs::read(scratch.list()).unwrap()).unwrap();
    list[0]["futureField"] = serde_json::json!({"keep": true});
    list.push(serde_json::json!({"id": "cloud.future", "kind": "something else"}));
    std::fs::write(scratch.list(), serde_json::to_vec(&list).unwrap()).unwrap();
    let mut reopened = CloudProviderStore::open(&scratch.list(), vault.clone());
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
    let written: Vec<Value> =
        serde_json::from_slice(&std::fs::read(scratch.list()).unwrap()).unwrap();
    assert_eq!(written.len(), 3);
    assert!(written.iter().any(|entry| entry["id"] == "cloud.future"));
    assert_eq!(written[0]["futureField"], serde_json::json!({"keep": true}));
    assert_eq!(written[0]["id"], id.as_str());
    // Not a list at all: the screen is told, nothing is changed, and no key is written.
    std::fs::write(scratch.list(), b"{\"not\": \"a list\"}").unwrap();
    let mut locked = CloudProviderStore::open(&scratch.list(), vault.clone());
    assert_eq!(locked.failure(), Some(UNREADABLE_FILE));
    let held = vault.providers().unwrap().len();
    assert_eq!(locked.add(&form()), Err(LOCKED.to_owned()));
    assert_eq!(
        vault.providers().unwrap().len(),
        held,
        "the key was not written"
    );
    assert_eq!(
        std::fs::read(scratch.list()).unwrap(),
        b"{\"not\": \"a list\"}"
    );
}

#[test]
fn a_change_reads_the_list_again_and_a_key_no_entry_owns_is_forgotten_on_open() {
    let scratch = Scratch::new("shared");
    let vault = scratch.vault();
    let mut ours = CloudProviderStore::open(&scratch.list(), vault.clone());
    let mut theirs = CloudProviderStore::open(&scratch.list(), vault.clone());
    let first = ours.add(&form()).unwrap();
    // The other program had read the list before our change: its change keeps ours.
    let second = theirs
        .add(&CloudSpeechForm {
            name: "Second".to_owned(),
            ..form()
        })
        .unwrap();
    let ids: Vec<String> = ours.configurations().iter().map(|c| c.id.clone()).collect();
    assert_eq!(
        ids,
        std::slice::from_ref(&first),
        "ours has not looked again yet"
    );
    ours.remove(&first).unwrap();
    let again = CloudProviderStore::open(&scratch.list(), vault.clone());
    let ids: Vec<String> = again
        .configurations()
        .iter()
        .map(|c| c.id.clone())
        .collect();
    assert_eq!(ids, std::slice::from_ref(&second));
    // A crash between the key and the list leaves a key no entry names, and a key of another kind
    // that is not ours is left alone.
    vault.save("cloud.orphan-000001", "sk-orphan").unwrap();
    vault.save("elsewhere", "sk-other").unwrap();
    let swept = CloudProviderStore::open(&scratch.list(), vault.clone());
    let mut held = vault.providers().unwrap();
    held.sort();
    assert_eq!(held, [second, "elsewhere".to_owned()]);
    assert_eq!(swept.configurations().len(), 1);
}

#[test]
fn removing_a_provider_whose_list_cannot_be_written_leaves_it_and_its_key_as_they_were() {
    let scratch = Scratch::new("restore");
    let (vault, mut store) = scratch.store();
    let id = store.add(&form()).unwrap();
    // The list's place is taken by a folder, so it cannot be written (and cannot be read as a list).
    let saved = std::fs::read(scratch.list()).unwrap();
    std::fs::remove_file(scratch.list()).unwrap();
    std::fs::create_dir(scratch.list()).unwrap();
    assert!(store.remove(&id).is_err());
    assert!(
        key_of(&vault, &id).is_some(),
        "the key stays with its provider"
    );
    std::fs::remove_dir(scratch.list()).unwrap();
    std::fs::write(scratch.list(), saved).unwrap();
    assert_eq!(
        CloudProviderStore::open(&scratch.list(), vault)
            .configurations()
            .len(),
        1
    );
}

#[test]
fn a_list_or_a_key_larger_than_it_can_be_is_not_read() {
    let scratch = Scratch::new("large");
    std::fs::create_dir_all(&scratch.0).unwrap();
    std::fs::write(
        scratch.list(),
        vec![b' '; (MAXIMUM_LIST_BYTES + 1) as usize],
    )
    .unwrap();
    let store = CloudProviderStore::open(&scratch.list(), Arc::new(MemoryKeyVault::default()));
    assert_eq!(store.failure(), Some(UNREADABLE_FILE));
    let vault = scratch.vault();
    vault.save("cloud.big-000001", "sk-test").unwrap();
    let path = scratch.0.join("keys").join("cloud.big-000001.key");
    std::fs::write(
        &path,
        vec![b'k'; soyeht_platform::secret::MAX_SECRET_BYTES + 1],
    )
    .unwrap();
    assert_eq!(
        vault.key("cloud.big-000001").err(),
        Some(KeyFailure::Storage)
    );
}

#[test]
fn the_file_and_its_folder_are_for_the_owner_alone() {
    let scratch = Scratch::new("owner");
    let mut store = CloudProviderStore::open(&scratch.list(), scratch.vault());
    store.add(&form()).unwrap();
    let file = std::fs::File::open(scratch.list()).unwrap();
    assert!(soyeht_platform::fs::file_is_owner_only(&file).unwrap());
}

#[test]
fn a_form_never_prints_its_key() {
    let shown = format!("{:?}", form());
    assert!(!shown.contains("sk-test") && shown.contains("<redacted>"));
}

/// A vault that, once it has saved a key, tells the test and waits to be let go on: the time in which the
/// list of the provider is not yet written.
struct Pausing {
    inner: FileKeyVault,
    saved: std::sync::mpsc::Sender<()>,
    go: std::sync::Mutex<std::sync::mpsc::Receiver<()>>,
}

impl ProviderKeyVault for Pausing {
    fn key(&self, provider: &str) -> Result<Option<soyeht_platform::secret::Secret>, KeyFailure> {
        self.inner.key(provider)
    }

    fn save(&self, provider: &str, key: &str) -> Result<(), KeyFailure> {
        self.inner.save(provider, key)?;
        self.saved.send(()).unwrap();
        self.go
            .lock()
            .unwrap()
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap();
        Ok(())
    }

    fn forget(&self, provider: &str) -> Result<(), KeyFailure> {
        self.inner.forget(provider)
    }

    fn providers(&self) -> Result<Vec<String>, KeyFailure> {
        self.inner.providers()
    }
}

#[test]
fn a_store_opened_between_the_key_and_the_list_of_an_add_does_not_wait_and_forgets_nothing() {
    let scratch = Scratch::new("race");
    let (saved, saw) = std::sync::mpsc::channel();
    let (let_go, go) = std::sync::mpsc::channel();
    let slow = Arc::new(Pausing {
        inner: FileKeyVault::new(scratch.0.join("keys")),
        saved,
        go: std::sync::Mutex::new(go),
    });
    let list = scratch.list();
    let adding = {
        let (list, slow) = (list.clone(), slow.clone());
        std::thread::spawn(move || CloudProviderStore::open(&list, slow).add(&form()))
    };
    // The key is on disk and the list is not: this is when another program opens the store.
    saw.recv_timeout(Duration::from_secs(10)).unwrap();
    let held = scratch.vault().providers().unwrap();
    assert_eq!(held.len(), 1);
    // Opening tries the lock once (it runs on the window's thread): it does not wait for the change in
    // progress, and sweeps nothing, so the new key stays.
    let (opened, tries) = opened_counting_tries(&list, scratch.vault());
    assert_eq!(tries, 1, "it tried the lock once and did not wait");
    assert!(opened.configurations().is_empty());
    assert_eq!(
        scratch.vault().providers().unwrap(),
        held,
        "the new key was not swept"
    );
    let_go.send(()).unwrap();
    let id = adding.join().unwrap().unwrap();
    // Once the change is done, the next open sees the provider with its key.
    let seen = CloudProviderStore::open(&list, scratch.vault()).configurations();
    assert_eq!(
        seen.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
        [id.as_str()]
    );
    assert!(
        key_of(&scratch.vault(), &id).is_some(),
        "the key is still there"
    );
}

thread_local! {
    /// How many times the thread has tried a lock through `counted_try`.
    static TRIES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn counted_try(file: &File) -> std::io::Result<FileLock> {
    TRIES.set(TRIES.get() + 1);
    try_lock_file(file)
}

/// Opens the list as the window does, and says how many times it tried the lock: a count, where a clock
/// would flake on a loaded host.
fn opened_counting_tries(list: &Path, vault: Arc<FileKeyVault>) -> (CloudProviderStore, usize) {
    TRIES.set(0);
    let store = CloudProviderStore::open_with(list, vault, LOCK_WAIT, counted_try);
    (store, TRIES.get())
}

/// The lock file of a list, held by "another program" (a handle of its own) until it is dropped.
fn held_by_another(scratch: &Scratch) -> File {
    std::fs::create_dir_all(&scratch.0).unwrap();
    let other = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(scratch.list().with_extension("lock"))
        .unwrap();
    other.lock().unwrap();
    other
}

/// Tries `done` until it is true, for up to a minute. A lock goes with the last descriptor of its open
/// file, and a descriptor that another thread's `fork` has not yet closed on `exec` keeps it for a moment
/// (the transport tests of this crate start `curl`): a program that has let go of the lock can still be
/// found holding it by the very next try. Seen on a Linux host under load, and reproduced at will with
/// threads that start processes while a test drops a lock and opens the list.
fn eventually(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !done() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_change_waits_a_bounded_time_for_the_lock_and_then_says_the_list_was_not_saved() {
    let scratch = Scratch::new("bounded");
    let (vault, mut store) = scratch.store();
    store.wait = Duration::from_millis(150);
    let other = held_by_another(&scratch);
    let started = Instant::now();
    assert_eq!(store.add(&form()), Err(NOT_SAVED.to_owned()));
    assert_eq!(
        store.set_key("cloud.any-000001", "sk-test-2"),
        Err(NOT_SAVED.to_owned())
    );
    assert_eq!(store.remove("cloud.any-000001"), Err(NOT_SAVED.to_owned()));
    let waited = started.elapsed();
    // It waited for the lock (three tries of 150 ms, which a sleep never cuts short) and not for ever,
    // and wrote nothing.
    assert!(
        waited >= Duration::from_millis(450) && waited < Duration::from_secs(60),
        "{waited:?}"
    );
    assert!(vault.providers().unwrap().is_empty() && !scratch.list().exists());
    // The other program ends its change: the same store now works.
    drop(other);
    eventually("the same store works", || match store.add(&form()) {
        Ok(_) => true,
        // The lock is still held for a moment: the one answer that is tried again.
        Err(said) if said == NOT_SAVED => false,
        Err(said) => panic!("{said}"),
    });
}

#[test]
fn opening_the_list_tries_the_lock_once_and_sweeps_nothing_while_it_is_held() {
    let scratch = Scratch::new("once");
    let vault = scratch.vault();
    vault.save("cloud.orphan-000001", "sk-orphan").unwrap();
    let other = held_by_another(&scratch);
    let (store, tries) = opened_counting_tries(&scratch.list(), vault.clone());
    assert_eq!(tries, 1, "it tried the lock once and did not wait");
    assert!(store.configurations().is_empty());
    assert_eq!(
        vault.providers().unwrap(),
        ["cloud.orphan-000001"],
        "nothing was swept"
    );
    drop(other);
    eventually("the next open sweeps it", || {
        CloudProviderStore::open(&scratch.list(), vault.clone());
        vault.providers().unwrap().is_empty()
    });
}

fn no_locks_here(_: &File) -> std::io::Result<FileLock> {
    Ok(FileLock::Unsupported)
}

#[test]
fn a_file_system_with_no_locks_goes_on_without_one_and_sweeps_nothing() {
    let scratch = Scratch::new("unsupported");
    let vault = scratch.vault();
    // A key with no list: with no lock it cannot be told from the key of an add in progress.
    vault.save("cloud.orphan-000001", "sk-orphan").unwrap();
    let mut store = CloudProviderStore::open_with(
        &scratch.list(),
        vault.clone(),
        Duration::from_millis(50),
        no_locks_here,
    );
    assert_eq!(
        vault.providers().unwrap(),
        ["cloud.orphan-000001"],
        "nothing was swept"
    );
    // A change works and is not told it failed.
    let id = store.add(&form()).unwrap();
    store.set_key(&id, "sk-test-2").unwrap();
    store.remove(&id).unwrap();
    assert!(store.configurations().is_empty());
    // A program that can lock sweeps it.
    CloudProviderStore::open(&scratch.list(), vault.clone());
    assert!(vault.providers().unwrap().is_empty());
}

#[test]
fn a_person_who_never_used_the_voice_gets_no_folder_and_no_lock_file_at_launch() {
    let scratch = Scratch::new("nothing");
    let list = scratch.0.join("voice").join("cloud-providers.json");
    let store = CloudProviderStore::open(
        &list,
        Arc::new(FileKeyVault::new(scratch.0.join("voice/keys"))),
    );
    assert!(store.configurations().is_empty() && store.failure().is_none());
    assert!(!scratch.0.join("voice").exists(), "launch made nothing");
    // The first change makes the folder, the list and the lock file, owner-only.
    let mut store = store;
    store.add(&form()).unwrap();
    let lock = File::open(list.with_extension("lock")).unwrap();
    assert!(soyeht_platform::fs::file_is_owner_only(&lock).unwrap());
}
