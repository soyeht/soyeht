//! The cloud speech providers the person added on this device, for the Voice panel of Preferences (ADR
//! 0166 section 5): the list (`CloudProviderStore`, a file in the voice folder), the keys (the vault, a file
//! of its own for each in a folder only the person can read), and the Test that makes one real request of
//! each thing a provider offers. The key goes from the field to the vault and nowhere else: it is not in
//! the list, not in a row, not in a log line, and never shown again. The catalogue is made again from the list
//! when it changed (`VoiceModels::catalogue`), so the providers the voice loop can reach are the ones in it.
//!
//! The tests run on a thread of their own and wake the window; a row says only what a test found by the
//! fixed sentence and the kind of the error, never the provider's own words.

use crate::voice_models::lock;
use crate::voice_session::NORMAL_PACE;
use soyeht_voice::Wake;
use soyeht_voice_providers::{
    CloudProviderStore, CloudRequests, CloudSpeechConfiguration, CloudSpeechError, CloudSpeechForm,
    CurlTransport, ProviderKeyVault, cloud_disclosure,
};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// The words a provider that speaks is asked to say.
const HELLO: &str = "Hello.";

/// What a test of one provider found for one thing it offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TestLine {
    /// "Hearing" or "Voice".
    pub(crate) what: &'static str,
    /// None when the provider answered; else the kind of the error and the fixed sentence for it.
    pub(crate) problem: Option<(&'static str, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Test {
    Running,
    Finished(Vec<TestLine>),
}

/// One provider as the panel draws it.
pub(crate) struct Provider {
    pub(crate) id: String,
    pub(crate) name: String,
    /// "Hears and speaks", "Hears" or "Speaks".
    pub(crate) offers: &'static str,
    pub(crate) host: String,
    /// What it receives, in one sentence.
    pub(crate) disclosure: String,
    pub(crate) requires_key: bool,
    pub(crate) has_key: bool,
    /// Why the provider cannot be used as it is kept, or none.
    pub(crate) problem: Option<&'static str>,
    pub(crate) test: Option<Test>,
}

#[derive(Default)]
struct Tests {
    next: u64,
    by_id: HashMap<String, (u64, Test)>,
}

impl Tests {
    /// Ends the run `stamp` of `id`, unless a newer one or a change of the provider took its
    /// place. Without lines it never ran.
    fn settle(&mut self, id: &str, stamp: u64, lines: Option<Vec<TestLine>>) -> bool {
        let current = self.by_id.get(id).is_some_and(|(at, _)| *at == stamp);
        if current
            && self.by_id.remove(id).is_some()
            && let Some(lines) = lines
        {
            let finished = (stamp, Test::Finished(lines));
            self.by_id.insert(id.to_owned(), finished);
        }
        current
    }
}

pub(crate) struct CloudProviders {
    store: Mutex<CloudProviderStore>,
    vault: Arc<dyn ProviderKeyVault>,
    /// Where the recordings of a test are written for `curl` to read.
    uploads: PathBuf,
    /// The providers that have a key, as the last look at the vault said: the panel never asks the
    /// disk while it draws, and never reads a key.
    keys: Mutex<HashSet<String>>,
    tests: Mutex<Tests>,
    wake: Wake,
}

impl CloudProviders {
    pub(crate) fn open(
        file: &std::path::Path,
        vault: Arc<dyn ProviderKeyVault>,
        uploads: PathBuf,
        wake: Wake,
    ) -> Arc<Self> {
        let store = CloudProviderStore::open(file, Arc::clone(&vault));
        let providers = Arc::new(Self {
            store: Mutex::new(store),
            vault,
            uploads,
            keys: Mutex::default(),
            tests: Mutex::default(),
            wake,
        });
        providers.look_at_keys();
        providers
    }

    /// The providers kept, in the order they were added.
    pub(crate) fn configurations(&self) -> Vec<CloudSpeechConfiguration> {
        lock(&self.store).configurations().to_vec()
    }

    /// Why the saved list could not be read in full, or none.
    pub(crate) fn failure(&self) -> Option<String> {
        lock(&self.store).failure().map(str::to_owned)
    }

    pub(crate) fn rows(&self) -> Vec<Provider> {
        let keys = lock(&self.keys);
        let tests = lock(&self.tests);
        self.configurations()
            .into_iter()
            .map(|configuration| Provider {
                has_key: keys.contains(&configuration.id),
                offers: configuration.offers(),
                test: tests
                    .by_id
                    .get(&configuration.id)
                    .map(|(_, test)| test.clone()),
                disclosure: cloud_disclosure(&configuration).disclosure(),
                host: configuration.host(),
                problem: configuration.problem(),
                requires_key: configuration.requires_key,
                id: configuration.id,
                name: configuration.name,
            })
            .collect()
    }

    /// Looks at the vault for which providers have a key (attributes only, never the key), as a
    /// screen that has just appeared does: a key removed elsewhere is noticed.
    pub(crate) fn look_at_keys(&self) {
        let present = lock(&self.store).keys_present();
        *lock(&self.keys) = present;
    }

    /// Makes a change to the list or to a key, and looks again: the keys are looked at and the window
    /// redraws. What a test found for `id` is no longer true. The catalogue is made again by whoever asks
    /// for it next, as it sees the list is not the one it was made from.
    fn edit(
        &self,
        id: Option<&str>,
        change: impl FnOnce(&mut CloudProviderStore) -> Result<(), String>,
    ) -> Result<(), String> {
        change(&mut lock(&self.store))?;
        if let Some(id) = id {
            lock(&self.tests).by_id.remove(id);
        }
        self.look_at_keys();
        (self.wake)();
        Ok(())
    }

    /// Keeps a new provider with its key. The key is in `form` only until it is in the vault.
    pub(crate) fn add(&self, form: &CloudSpeechForm) -> Result<(), String> {
        self.edit(None, |store| store.add(form).map(drop))
    }

    pub(crate) fn remove(&self, id: &str) -> Result<(), String> {
        self.edit(Some(id), |store| store.remove(id))
    }

    pub(crate) fn set_key(&self, id: &str, key: &str) -> Result<(), String> {
        self.edit(Some(id), |store| store.set_key(id, key))
    }

    pub(crate) fn clear_key(&self, id: &str) -> Result<(), String> {
        self.edit(Some(id), |store| store.clear_key(id))
    }

    /// Asks the provider for one answer of each thing it offers, with nothing the person said: a second
    /// of silence to transcribe and a short word to speak. It sends to the provider's own address, as
    /// every use of it does.
    pub(crate) fn test(self: &Arc<Self>, id: &str) {
        self.test_with(id, Self::run_test);
    }

    fn test_with(
        self: &Arc<Self>,
        id: &str,
        run: impl FnOnce(&Self, &CloudSpeechConfiguration) -> Vec<TestLine> + Send + 'static,
    ) {
        let Some(configuration) = self
            .configurations()
            .into_iter()
            .find(|configuration| configuration.id == id)
        else {
            return;
        };
        let stamp = {
            let mut tests = lock(&self.tests);
            if tests
                .by_id
                .get(id)
                .is_some_and(|(_, test)| *test == Test::Running)
            {
                return;
            }
            tests.next += 1;
            let stamp = tests.next;
            tests.by_id.insert(id.to_owned(), (stamp, Test::Running));
            stamp
        };
        (self.wake)();
        let providers = Arc::clone(self);
        let spawned = std::thread::Builder::new()
            .name("soyeht-cloud-test".to_owned())
            .spawn(move || {
                let lines = run(&providers, &configuration);
                if lock(&providers.tests).settle(&configuration.id, stamp, Some(lines)) {
                    (providers.wake)();
                }
            });
        if let Err(error) = spawned {
            soyeht_platform::log::failure("voice.cloud_test_thread_not_started", &error);
            lock(&self.tests).settle(id, stamp, None);
        }
    }

    fn run_test(&self, configuration: &CloudSpeechConfiguration) -> Vec<TestLine> {
        let requests = CloudRequests {
            configuration: configuration.clone(),
            vault: Arc::clone(&self.vault),
            transport: Arc::new(CurlTransport::new(self.uploads.clone())),
        };
        test_requests(&requests)
    }
}

fn test_requests(requests: &CloudRequests) -> Vec<TestLine> {
    let mut lines = Vec::new();
    let mut network_failure = None;
    if requests.configuration.transcribes() {
        let silence = vec![0.0_f32; soyeht_voice::SAMPLE_RATE];
        let result = requests.transcribe(&silence, None, &[]).map(drop);
        if let Err(error @ (CloudSpeechError::Unreachable | CloudSpeechError::TimedOut)) = &result {
            network_failure = Some(error.clone());
        }
        lines.push(line("Hearing", result));
    }
    if requests.configuration.speaks() {
        let result = match network_failure {
            Some(error) => Err(error),
            None => {
                let voice = requests.configuration.voices.first().map(String::as_str);
                requests.speak(HELLO, voice, NORMAL_PACE).map(drop)
            }
        };
        lines.push(line("Voice", result));
    }
    lines
}

fn line(what: &'static str, result: Result<(), CloudSpeechError>) -> TestLine {
    TestLine {
        what,
        problem: result.err().map(|error| {
            soyeht_platform::log::event("voice.cloud_test_failed", &[("kind", error.kind())]);
            // The words of an error are fixed, except the reason of audio that cannot be read, which
            // is the kind alone: it comes from what the provider sent.
            let sentence = match &error {
                CloudSpeechError::UnsupportedAudio(_) => {
                    "The voice returned audio that cannot be read.".to_owned()
                }
                other => other.to_string(),
            };
            (error.kind(), sentence)
        }),
    }
}

/// A folder for one test, removed when the test ends: the tests of the cloud providers leave fake key
/// files in it.
#[cfg(test)]
pub(crate) struct Scratch(pub(crate) PathBuf);

#[cfg(test)]
impl Scratch {
    pub(crate) fn new(name: &str) -> Self {
        let folder =
            std::env::temp_dir().join(format!("soyeht-cloud-ui-{name}-{}", std::process::id()));
        drop(std::fs::remove_dir_all(&folder));
        Self(folder)
    }
}

/// The form of a provider that hears, at `address`, with a fake key.
#[cfg(test)]
pub(crate) fn stub_form(address: &str) -> CloudSpeechForm {
    CloudSpeechForm {
        name: "Stub".to_owned(),
        address: address.to_owned(),
        hearing_model: "listen-1".to_owned(),
        speech_model: String::new(),
        voices: String::new(),
        requires_key: true,
        key: "sk-fake-key".to_owned(),
    }
}

#[cfg(test)]
impl Drop for Scratch {
    fn drop(&mut self) {
        drop(std::fs::remove_dir_all(&self.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn providers(scratch: &Scratch) -> Arc<CloudProviders> {
        let folder = &scratch.0;
        let vault = Arc::new(soyeht_voice_providers::FileKeyVault::new(
            folder.join("keys"),
        ));
        CloudProviders::open(
            &folder.join("cloud-providers.json"),
            vault,
            folder.join("uploads"),
            Arc::new(|| {}),
        )
    }

    #[test]
    fn a_provider_is_listed_with_what_it_offers_and_receives_and_whether_it_has_a_key_and_not_the_key()
     {
        let scratch = Scratch::new("rows");
        let providers = providers(&scratch);
        providers
            .add(&stub_form("https://speech.example.com/v1"))
            .unwrap();
        let rows = providers.rows();
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        assert_eq!(
            (row.name.as_str(), row.offers, row.host.as_str()),
            ("Stub", "Hears", "speech.example.com")
        );
        assert_eq!(
            row.disclosure,
            "Sends your voice, your vocabulary to speech.example.com."
        );
        assert!(row.has_key && row.requires_key && row.problem.is_none());
        assert!(!format!("{:?}", row.id).contains("sk-fake"));
        let id = row.id.clone();
        providers.clear_key(&id).unwrap();
        assert!(!providers.rows()[0].has_key);
        providers.set_key(&id, "sk-fake-key-2").unwrap();
        assert!(providers.rows()[0].has_key);
        providers.remove(&id).unwrap();
        assert!(providers.rows().is_empty());
    }

    #[test]
    fn a_test_that_cannot_reach_the_provider_says_the_kind_and_the_fixed_sentence_only() {
        let scratch = Scratch::new("test");
        let providers = providers(&scratch);
        // Nothing listens on this port of this computer, so the request fails to connect.
        providers.add(&stub_form("http://127.0.0.1:9/v1")).unwrap();
        let id = providers.rows()[0].id.clone();
        providers.test(&id);
        let finished = (0..2_000).find_map(|_| {
            std::thread::sleep(Duration::from_millis(10));
            match providers.rows()[0].test.clone() {
                Some(Test::Finished(lines)) => Some(lines),
                _ => None,
            }
        });
        let lines = finished.expect("the test ends");
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].what, "Hearing");
        let (kind, sentence) = lines[0].problem.clone().unwrap();
        assert_eq!(kind, "unreachable");
        assert_eq!(sentence, "The provider could not be reached.");
    }

    #[test]
    fn a_network_failure_on_hearing_skips_voice_while_other_failures_still_ask_it() {
        use soyeht_voice_providers::{Post, Reply, Transport};
        use std::sync::atomic::{AtomicUsize, Ordering};

        struct FakeTransport {
            calls: AtomicUsize,
            answer: Result<u16, CloudSpeechError>,
        }
        impl Transport for FakeTransport {
            fn post(&self, _: &Post) -> Result<Reply, CloudSpeechError> {
                self.calls.fetch_add(1, Ordering::Relaxed);
                self.answer.clone().map(|status| Reply {
                    status,
                    body: Vec::new(),
                })
            }
        }

        let scratch = Scratch::new("skip-voice");
        let vault: Arc<dyn ProviderKeyVault> = Arc::new(soyeht_voice_providers::FileKeyVault::new(
            scratch.0.join("keys"),
        ));
        let configuration = CloudSpeechConfiguration {
            id: "cloud.both".to_owned(),
            name: "Both".to_owned(),
            base_url: "http://127.0.0.1:8080/v1".to_owned(),
            requires_key: false,
            transcription_model: Some("listen-1".to_owned()),
            speech_model: Some("speak-1".to_owned()),
            voices: vec!["river".to_owned()],
            languages: vec!["en".to_owned()],
            terms_url: None,
        };
        for error in [CloudSpeechError::Unreachable, CloudSpeechError::TimedOut] {
            let transport = Arc::new(FakeTransport {
                calls: AtomicUsize::new(0),
                answer: Err(error),
            });
            let requests = CloudRequests {
                configuration: configuration.clone(),
                vault: Arc::clone(&vault),
                transport: transport.clone(),
            };
            let lines = test_requests(&requests);
            assert_eq!(transport.calls.load(Ordering::Relaxed), 1);
            assert_eq!(lines.len(), 2);
            assert_eq!((lines[0].what, lines[1].what), ("Hearing", "Voice"));
            assert_eq!(lines[0].problem, lines[1].problem);
            assert!(lines[0].problem.is_some());
        }
        let transport = Arc::new(FakeTransport {
            calls: AtomicUsize::new(0),
            answer: Ok(404),
        });
        let requests = CloudRequests {
            configuration,
            vault,
            transport: transport.clone(),
        };
        let lines = test_requests(&requests);
        assert_eq!(transport.calls.load(Ordering::Relaxed), 2);
        assert_eq!(lines.len(), 2);
    }
}

#[cfg(test)]
mod stale_tests;
