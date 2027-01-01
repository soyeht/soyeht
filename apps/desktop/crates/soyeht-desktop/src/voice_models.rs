//! The voice models of this device, as the Voice panel of Preferences and the voice sessions share
//! them (ADR 0166, slice 8a): where they are kept, the catalogue over them, what is installed, and the
//! installs and removals the person asked for. Nothing is fetched before the person presses Install;
//! every install and removal runs on a thread of its own and wakes the window when it moves, so the
//! window never waits for the disk or the network.
//!
//! Every model goes through `VoiceCatalogue::install` (a file is the unit of progress and of
//! cancelling: the file in flight finishes, and the files already kept are not fetched again by
//! the next install).

pub(crate) mod runtime;

use crate::cloud_providers::CloudProviders;
use crate::voice_choices::choices_of;
use soyeht_client::avatar_settings::Choices;
use soyeht_voice::Wake;
use soyeht_voice_models::catalogue::{PinnedModel, SILERO_VAD, SMART_TURN};
use soyeht_voice_models::speech_catalogue::{KOKORO, WHISPER_SMALL};
use soyeht_voice_models::{RuntimeDownload, VoiceModelStore, install_failure_text};
use soyeht_voice_providers::{CloudSpeechConfiguration, FileKeyVault, VoiceCatalogue};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

/// What a model is for, which the panel says before its name, as the Mac's does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Role {
    Hearing,
    Voice,
    VoiceDetection,
    TurnDetection,
}

impl Role {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Hearing => "Hearing",
            Self::Voice => "Voice",
            Self::VoiceDetection => "Voice detection",
            Self::TurnDetection => "Turn detection",
        }
    }
}

/// One model the panel offers.
pub(crate) struct Entry {
    pub(crate) role: Role,
    pub(crate) model: &'static PinnedModel,
    pub(crate) summary: &'static str,
}

/// The models of the loop, hearing first, as the Mac lists them. The ONNX Runtime they run on comes
/// with the first one that is installed.
pub(crate) const ENTRIES: [Entry; 4] = [
    Entry {
        role: Role::Hearing,
        model: &WHISPER_SMALL,
        summary: "Listens on this device, in English, Portuguese and many other languages, with no key and nothing sent anywhere.",
    },
    Entry {
        role: Role::Voice,
        model: &KOKORO,
        summary: "Speaks English on this device, with no key and nothing sent anywhere.",
    },
    Entry {
        role: Role::VoiceDetection,
        model: &SILERO_VAD,
        summary: "Tells a voice from other sounds, on this device. Nothing is sent anywhere.",
    },
    Entry {
        role: Role::TurnDetection,
        model: &SMART_TURN,
        summary: "Tells a pause to think from the end of a turn, on this device. Nothing is sent anywhere.",
    },
];

/// What the panel says above the models.
pub(crate) const INTRO: &str = "Optional. Nothing is downloaded until you press Install. Without a hearing and a voice model, the avatar needs a cloud provider to listen and to speak; without the two detection models it takes the loudness of your microphone and a pause for the end of your turn. The first model you install also downloads the ONNX Runtime that they all run on, from files.pythonhosted.org.";

/// How a model stands.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum State {
    NotInstalled,
    /// The share of the bytes done, 0 to 1, and whether the person asked to stop.
    Installing {
        fraction: f32,
        cancelling: bool,
    },
    Installed,
    /// The install ended with this reason, in words for the person.
    Failed(String),
}

/// One line of the panel.
pub(crate) struct Row {
    pub(crate) entry: &'static Entry,
    pub(crate) state: State,
    /// The runtime this model's install fetches too, until one is on disk.
    pub(crate) runtime: Option<RuntimeDownload>,
    /// Another download that writes the runtime folder is running, so this install waits.
    pub(crate) busy: bool,
    /// Files of this model are on disk while the model is not whole, and no install of it runs.
    pub(crate) partial: bool,
    /// Why the last removal failed, until the next change.
    pub(crate) removal_failure: Option<String>,
}

enum Phase {
    Installing(f32),
    Removing,
    Failed(String),
}

struct Job {
    phase: Phase,
    cancel: Arc<AtomicBool>,
}

/// The models of this device. One is shared by the Voice panel and by every voice session, so that a
/// removal lets go of what the sessions have loaded.
pub(crate) struct VoiceModels {
    pub(crate) store: Arc<VoiceModelStore>,
    /// The catalogue and the cloud providers it was made from: it is made again when the list changes.
    catalogue: Mutex<Option<(Vec<CloudSpeechConfiguration>, Arc<VoiceCatalogue>)>>,
    vault: Arc<FileKeyVault>,
    /// The cloud providers the person added, and the keys they use.
    pub(crate) cloud: Arc<CloudProviders>,
    wake: Wake,
    /// The models that were on disk at the last look, by id.
    installed: Mutex<HashSet<&'static str>>,
    /// Models with some files on disk while not whole, at the last look, by id.
    partial: Mutex<HashSet<&'static str>>,
    /// The runtime an install would fetch too, as the last look left it: none when it is on disk.
    runtime: Mutex<Option<RuntimeDownload>>,
    jobs: Mutex<HashMap<&'static str, Job>>,
    /// What the avatar screen offers, as the last look left it (`choices`).
    choices: Mutex<Arc<Choices>>,
    removal_failures: Mutex<HashMap<&'static str, String>>,
    /// The ONNX Runtime the models run on, which has a row of its own.
    runtime_card: runtime::Runtime,
}

impl VoiceModels {
    /// The models of the data folder `data`: they are kept in its `models` folder, which also holds the
    /// ONNX Runtime and the avatar build's models (one runtime for both). What is the person's own is in
    /// `voice`: the keys in `voice/keys` and the list of cloud providers, which holds no key, in
    /// `voice/cloud-providers.json`. Only `voice` is made private, never `data`. `wake` asks the window to
    /// look again when an install or a removal moves.
    pub(crate) fn over(data: &Path, wake: Wake) -> Arc<Self> {
        let voice = data.join("voice");
        let store = Arc::new(VoiceModelStore::new(data.join("models")));
        let vault = Arc::new(FileKeyVault::new(voice.join("keys")));
        let cloud = CloudProviders::open(
            &voice.join("cloud-providers.json"),
            vault.clone(),
            store.upload_folder(),
            wake.clone(),
        );
        Arc::new(Self {
            store,
            catalogue: Mutex::new(None),
            vault,
            cloud,
            wake,
            installed: Mutex::default(),
            partial: Mutex::default(),
            runtime: Mutex::default(),
            jobs: Mutex::default(),
            choices: Mutex::default(),
            removal_failures: Mutex::default(),
            runtime_card: runtime::Runtime::new(data.join("models")),
        })
    }

    /// The catalogue over the models and the person's cloud providers, which keeps what it has loaded.
    /// It looks at the disk when it is made, and is made again when the providers changed, so it is
    /// asked for by a thread that may wait, never by the window's.
    pub(crate) fn catalogue(&self) -> Arc<VoiceCatalogue> {
        let providers = self.cloud.configurations();
        let mut made = lock(&self.catalogue);
        match made.as_ref() {
            Some((from, catalogue)) if *from == providers => Arc::clone(catalogue),
            other => {
                // Only the cloud list changed: what is loaded stays loaded.
                let catalogue = Arc::new(match other {
                    Some((_, before)) => before.with_cloud(&providers),
                    None => {
                        VoiceCatalogue::new(Arc::clone(&self.store), self.vault.clone(), &providers)
                    }
                });
                *made = Some((providers, Arc::clone(&catalogue)));
                catalogue
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn catalogue_made(&self) -> bool {
        lock(&self.catalogue).is_some()
    }

    /// Whether a model being installed brings the runtime too, which is not on disk yet: a second
    /// install would write the same folder beside it.
    fn runtime_comes_with(&self, jobs: &HashMap<&'static str, Job>) -> bool {
        jobs.values()
            .any(|job| matches!(job.phase, Phase::Installing(_)))
            && !matches!(self.runtime_card.standing(), runtime::Standing::Installed)
    }

    /// The rows as they stand now, from what the last look and the running jobs say; it reads no
    /// disk.
    pub(crate) fn rows(&self) -> Vec<Row> {
        let installed = lock(&self.installed);
        let partial = lock(&self.partial);
        let jobs = lock(&self.jobs);
        let failures = lock(&self.removal_failures);
        let runtime = lock(&self.runtime);
        let runtime_busy = self.runtime_card.busy() || self.runtime_comes_with(&jobs);
        ENTRIES
            .iter()
            .map(|entry| {
                let id = entry.model.id;
                let phase = jobs.get(id).map(|job| &job.phase);
                let removing = matches!(phase, Some(Phase::Removing));
                let state = match phase {
                    Some(Phase::Installing(fraction)) => State::Installing {
                        fraction: *fraction,
                        cancelling: jobs
                            .get(id)
                            .is_some_and(|job| job.cancel.load(Ordering::Relaxed)),
                    },
                    Some(Phase::Failed(reason)) => State::Failed(reason.clone()),
                    Some(Phase::Removing) | None if installed.contains(id) => State::Installed,
                    Some(Phase::Removing) | None => State::NotInstalled,
                };
                let has_partial = partial.contains(id)
                    && !removing
                    && !matches!(state, State::Installing { .. } | State::Installed);
                Row {
                    entry,
                    state,
                    runtime: runtime.clone(),
                    busy: runtime_busy || removing,
                    partial: has_partial,
                    removal_failure: failures.get(id).cloned(),
                }
            })
            .collect()
    }

    /// The lists of the avatar screen as the last look left them: empty until the first look. It
    /// reads no disk.
    pub(crate) fn choices(&self) -> Arc<Choices> {
        Arc::clone(&lock(&self.choices))
    }

    /// Looks at the disk again, on a thread of its own, and wakes the window. Called when the panel
    /// opens and after every change.
    pub(crate) fn refresh(self: &Arc<Self>) {
        let models = Arc::clone(self);
        spawn("soyeht-voice-models-refresh", move || models.look());
    }

    /// Looks at the disk now, on the caller's thread: what a frame that is read in a test needs.
    #[cfg(all(test, feature = "dev-tools"))]
    pub(crate) fn look_now(&self) {
        self.look();
    }

    fn look(&self) {
        self.cloud.look_at_keys();
        let catalogue = self.catalogue();
        let now: HashSet<&'static str> = ENTRIES
            .iter()
            .map(|entry| entry.model)
            .filter(|model| catalogue.is_installed(model))
            .map(|model| model.id)
            .collect();
        let partial: HashSet<&'static str> = ENTRIES
            .iter()
            .map(|entry| entry.model)
            .filter(|model| !now.contains(model.id) && self.store.has_files(model))
            .map(|model| model.id)
            .collect();
        *lock(&self.choices) = Arc::new(choices_of(&catalogue, &now));
        *lock(&self.installed) = now;
        *lock(&self.partial) = partial;
        self.runtime_card.look();
        *lock(&self.runtime) = self.store.runtime_download();
        (self.wake)();
    }

    /// Starts to install the model `entry`, which is a press of its Install (or Retry) button.
    pub(crate) fn install(self: &Arc<Self>, entry: &'static Entry) {
        let cancel = Arc::new(AtomicBool::new(false));
        {
            let mut jobs = lock(&self.jobs);
            // The runtime's own install or removal uses the folder the models' installs use too.
            if self.runtime_card.busy()
                || is_busy(&jobs, entry.model.id)
                || self.runtime_comes_with(&jobs)
            {
                return;
            }
            jobs.insert(
                entry.model.id,
                Job {
                    phase: Phase::Installing(0.0),
                    cancel: Arc::clone(&cancel),
                },
            );
        }
        lock(&self.removal_failures).remove(entry.model.id);
        (self.wake)();
        let models = Arc::clone(self);
        spawn("soyeht-voice-models-install", move || {
            models.run_install(entry.model, &cancel);
        });
    }

    /// Asks the install of the model `entry` to stop after the file it is fetching.
    pub(crate) fn cancel(&self, entry: &'static Entry) {
        if let Some(job) = lock(&self.jobs).get(entry.model.id) {
            job.cancel.store(true, Ordering::Relaxed);
        }
        (self.wake)();
    }

    /// Takes the model `entry` off the disk, and lets go of it when it is loaded.
    pub(crate) fn remove(self: &Arc<Self>, entry: &'static Entry) {
        {
            let mut jobs = lock(&self.jobs);
            if is_busy(&jobs, entry.model.id) {
                return;
            }
            jobs.insert(
                entry.model.id,
                Job {
                    phase: Phase::Removing,
                    cancel: Arc::new(AtomicBool::new(false)),
                },
            );
        }
        let models = Arc::clone(self);
        spawn("soyeht-voice-models-remove", move || {
            let model = entry.model;
            match models.catalogue().remove(model) {
                Ok(()) => {
                    lock(&models.removal_failures).remove(model.id);
                }
                Err(error) => {
                    soyeht_platform::log::failure_with(
                        "voice.model_remove_failed",
                        &[("model", model.id)],
                        &error,
                    );
                    lock(&models.removal_failures)
                        .insert(model.id, "The files could not be removed.".to_owned());
                }
            }
            models.look();
            lock(&models.jobs).remove(model.id);
            (models.wake)();
        });
    }

    /// The install of `model` through the catalogue: the same path for every model.
    fn run_install(&self, model: &'static PinnedModel, cancel: &AtomicBool) {
        let result = self.catalogue().install(
            model,
            &mut |share| self.progress(model.id, share.clamp(0.0, 1.0) as f32),
            &|| cancel.load(Ordering::Relaxed),
        );
        self.finish_install(model.id, result, cancel);
    }

    fn finish_install(
        &self,
        id: &'static str,
        result: Result<(), soyeht_voice_models::InstallError>,
        cancel: &AtomicBool,
    ) {
        match result {
            Err(error) if !cancel.load(Ordering::Relaxed) => {
                if let Some(job) = lock(&self.jobs).get_mut(id) {
                    job.phase = Phase::Failed(install_failure_text(error));
                }
                // The runtime may have been downloaded before the model failed, so re-check disk.
                self.look();
            }
            // ignored: the person cancelled it, and the files it kept stay for the next install.
            Ok(()) | Err(_) => {
                self.look();
                lock(&self.jobs).remove(id);
                (self.wake)();
            }
        }
    }

    fn progress(&self, id: &'static str, fraction: f32) {
        if let Some(job) = lock(&self.jobs).get_mut(id)
            && matches!(job.phase, Phase::Installing(_))
        {
            job.phase = Phase::Installing(fraction);
        }
        (self.wake)();
    }
}

fn is_busy(jobs: &HashMap<&'static str, Job>, id: &str) -> bool {
    matches!(
        jobs.get(id),
        Some(Job {
            phase: Phase::Installing(_) | Phase::Removing,
            ..
        })
    )
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn spawn(name: &str, work: impl FnOnce() + Send + 'static) {
    if let Err(error) = std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(work)
    {
        soyeht_platform::log::failure("voice.models_thread_not_started", &error);
    }
}

/// The host of an address, as the person reads it: `huggingface.co` of
/// `https://huggingface.co/onnx-community/...`.
pub(crate) fn host_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.split(['/', '?', '#']).next().unwrap_or(rest)
}

/// The hosts a model is fetched from, each once, as a sentence part: "a", "a and b".
pub(crate) fn hosts_of(model: &PinnedModel) -> String {
    let mut hosts: Vec<&str> = Vec::new();
    for file in model.files {
        let host = host_of(file.url);
        if !hosts.contains(&host) {
            hosts.push(host);
        }
    }
    hosts.join(" and ")
}

/// What a model that is not installed says before the person agrees: the size and every host a press
/// of Install fetches from, the runtime's too while it is not on disk (the first install fetches it,
/// once for all the models).
pub(crate) fn offer_line(model: &PinnedModel, runtime: Option<&RuntimeDownload>) -> String {
    let model_part = format!("{} from {}", model.size_description, hosts_of(model));
    match runtime {
        None => format!("Not installed. Downloads {model_part}."),
        Some(runtime) => format!(
            "Not installed. Downloads {model_part}, and the ONNX Runtime the models run on (about {} MB, once for all of them) from {}.",
            runtime.bytes.div_ceil(BYTES_PER_MEGABYTE),
            runtime.host
        ),
    }
}

const BYTES_PER_MEGABYTE: u64 = 1_000_000;

/// What an install that runs says.
pub(crate) fn progress_line(fraction: f32, model: &PinnedModel, cancelling: bool) -> String {
    let percent = (fraction * 100.0).round();
    if cancelling {
        format!(
            "Stopping after this file ({percent}% of {})",
            model.size_description
        )
    } else {
        format!("Downloading {percent}% of {}", model.size_description)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use soyeht_voice_models::REDIRECTS;

    fn models() -> Arc<VoiceModels> {
        let folder =
            std::env::temp_dir().join(format!("soyeht-voice-models-test-{}", std::process::id()));
        VoiceModels::over(&folder, Arc::new(|| {}))
    }

    #[test]
    fn the_panel_lists_the_four_models_hearing_first_with_the_roles_of_the_mac() {
        let roles: Vec<_> = ENTRIES.iter().map(|entry| entry.role.label()).collect();
        assert_eq!(
            roles,
            ["Hearing", "Voice", "Voice detection", "Turn detection"]
        );
        // Every model goes through the catalogue's one path: none has a place of its own here.
        assert!(ENTRIES.iter().all(|entry| !entry.model.files.is_empty()));
    }

    #[test]
    fn an_address_is_read_as_its_host_and_a_model_names_each_host_once() {
        assert_eq!(
            host_of("https://huggingface.co/onnx-community/whisper-small/x"),
            "huggingface.co"
        );
        assert_eq!(
            host_of("https://raw.githubusercontent.com/a/b"),
            "raw.githubusercontent.com"
        );
        assert_eq!(hosts_of(&WHISPER_SMALL), "huggingface.co");
        assert_eq!(hosts_of(&SILERO_VAD), "raw.githubusercontent.com");
    }

    /// What an install of `model` fetches from, as the card and the privacy texts must name them: the
    /// hosts of the model's files and, while it is not on disk, the runtime's.
    fn runtime_to_fetch() -> RuntimeDownload {
        VoiceModelStore::new(std::env::temp_dir().join("soyeht-no-runtime-here"))
            .runtime_download()
            .expect("a runtime is pinned for the system the tests run on")
    }

    fn number_in_words(number: u32) -> &'static str {
        ["no", "one", "two", "three", "four", "five", "six", "seven"][number as usize]
    }

    fn hosts_fetched() -> Vec<String> {
        let mut hosts: Vec<String> = ENTRIES
            .iter()
            .flat_map(|entry| {
                hosts_of(entry.model)
                    .split(" and ")
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .collect();
        hosts.push(runtime_to_fetch().host);
        hosts
    }

    #[test]
    fn the_privacy_texts_and_the_cards_name_every_host_an_install_fetches_from_and_the_redirects() {
        // The Windows and Linux section of the policy only: the Mac's sections name some of the same
        // hosts, so the whole file would pass with a host removed from this one.
        let policy = include_str!("../../../../../PRIVACY.md");
        let start = policy
            .find("### The voice conversation on Windows and Linux")
            .expect("the policy has a section for the voice on Windows and Linux");
        let length = policy[start..]
            .find("### Model downloads")
            .expect("a section follows it");
        let texts = [
            (
                "PRIVACY-VOICE.txt",
                include_str!("../../../packaging/PRIVACY-VOICE.txt"),
            ),
            (
                "PRIVACY.md, Windows and Linux",
                &policy[start..start + length],
            ),
        ];
        let hosts = hosts_fetched();
        let redirects = format!("up to {} redirects", number_in_words(REDIRECTS));
        for (name, text) in texts {
            let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
            for host in &hosts {
                assert!(text.contains(host.as_str()), "{name} does not name {host}");
            }
            assert!(text.contains(&redirects), "{name} does not say {redirects}");
        }
        assert!(INTRO.contains(&runtime_to_fetch().host), "{INTRO}");
        // A first install fetches the runtime too: the card says so, with its size, for every model.
        let runtime = runtime_to_fetch();
        for entry in &ENTRIES {
            let line = offer_line(entry.model, Some(&runtime));
            for host in hosts_of(entry.model)
                .split(" and ")
                .chain([runtime.host.as_str()])
            {
                assert!(
                    line.contains(host),
                    "the card of {} lacks {host}: {line}",
                    entry.model.id
                );
            }
            assert!(line.contains(entry.model.size_description), "{line}");
            assert!(
                line.contains(&format!(
                    "about {} MB",
                    runtime.bytes.div_ceil(BYTES_PER_MEGABYTE)
                )),
                "{line}"
            );
        }
    }

    #[test]
    fn the_offer_says_the_size_and_where_it_comes_from_before_the_person_agrees() {
        assert_eq!(
            offer_line(&SMART_TURN, None),
            "Not installed. Downloads about 9 MB from huggingface.co."
        );
        let runtime = RuntimeDownload {
            host: "files.example.test".to_owned(),
            bytes: 22_518_865,
        };
        assert_eq!(
            offer_line(&SMART_TURN, Some(&runtime)),
            "Not installed. Downloads about 9 MB from huggingface.co, and the ONNX Runtime the models run on (about 23 MB, once for all of them) from files.example.test."
        );
        assert_eq!(
            progress_line(0.424, &WHISPER_SMALL, false),
            "Downloading 42% of about 250 MB"
        );
        assert!(progress_line(0.5, &WHISPER_SMALL, true).starts_with("Stopping after this file"));
    }

    #[test]
    fn the_rows_follow_what_is_installed_and_the_jobs_that_run_without_reading_the_disk() {
        let models = models();
        let states = |models: &VoiceModels| -> Vec<State> {
            models.rows().into_iter().map(|row| row.state).collect()
        };
        assert!(
            states(&models)
                .iter()
                .all(|state| *state == State::NotInstalled)
        );
        lock(&models.installed).insert("silero");
        lock(&models.jobs).insert(
            "kokoro",
            Job {
                phase: Phase::Installing(0.25),
                cancel: Arc::new(AtomicBool::new(false)),
            },
        );
        lock(&models.jobs).insert(
            "whisper-small",
            Job {
                phase: Phase::Failed("The voice model could not be fetched.".to_owned()),
                cancel: Arc::new(AtomicBool::new(false)),
            },
        );
        assert_eq!(
            states(&models),
            [
                State::Failed("The voice model could not be fetched.".to_owned()),
                State::Installing {
                    fraction: 0.25,
                    cancelling: false
                },
                State::Installed,
                State::NotInstalled,
            ]
        );
        // A press of Cancel is seen by the row at once.
        models.cancel(&ENTRIES[1]);
        assert!(matches!(
            models.rows()[1].state,
            State::Installing {
                cancelling: true,
                ..
            }
        ));
    }

    #[test]
    fn the_list_and_the_keys_are_in_the_voice_folder_and_the_models_in_their_own() {
        let scratch = crate::cloud_providers::Scratch::new("layout");
        let data = &scratch.0;
        std::fs::create_dir_all(data).unwrap();
        let models = VoiceModels::over(data, Arc::new(|| {}));
        let form = crate::cloud_providers::stub_form("https://speech.example.com/v1");
        models.cloud.add(&form).unwrap();
        let id = models.cloud.rows()[0].id.clone();
        // The list and the key, and nothing else of the person's, are under `voice`.
        assert!(data.join("voice/cloud-providers.json").is_file());
        assert!(data.join(format!("voice/keys/{id}.key")).is_file());
        // The models folder holds neither, and the data folder itself was not made private.
        assert!(!data.join("models").join("cloud-providers.json").exists());
        assert_eq!(models.store.upload_folder(), data.join("models/uploads"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(data, std::fs::Permissions::from_mode(0o755)).unwrap();
            models.cloud.set_key(&id, "sk-fake-key-2").unwrap();
            let mode = std::fs::metadata(data).unwrap().permissions().mode() & 0o777;
            assert_eq!(
                mode, 0o755,
                "the data folder is not the voice code's to change"
            );
        }
    }

    #[test]
    fn the_catalogue_is_made_again_when_a_cloud_provider_is_added_or_removed_and_not_before() {
        let scratch = crate::cloud_providers::Scratch::new("catalogue");
        let models = VoiceModels::over(&scratch.0, Arc::new(|| {}));
        let before = models.catalogue();
        assert!(Arc::ptr_eq(&before, &models.catalogue()), "nothing changed");
        let form = crate::cloud_providers::stub_form("https://speech.example.com/v1");
        models.cloud.add(&form).unwrap();
        let after = models.catalogue();
        assert!(!Arc::ptr_eq(&before, &after));
        let cloud_ids = |catalogue: &VoiceCatalogue| {
            catalogue
                .recognizers()
                .iter()
                .filter(|provider| provider.info.id.starts_with("cloud."))
                .count()
        };
        assert_eq!((cloud_ids(&before), cloud_ids(&after)), (0, 1));
        let id = models.cloud.rows()[0].id.clone();
        models.cloud.remove(&id).unwrap();
        assert_eq!(cloud_ids(&models.catalogue()), 0);
    }

    #[test]
    fn a_partial_model_offers_removal_except_while_installing_and_removal_clears_it() {
        let scratch = crate::cloud_providers::Scratch::new("partial-model");
        let (done, woken) = std::sync::mpsc::channel();
        let models = VoiceModels::over(
            &scratch.0,
            Arc::new(move || {
                let _ = done.send(());
            }),
        );
        let entry = &ENTRIES[0];
        let first = models.store.file_path(entry.model, 0);
        std::fs::create_dir_all(first.parent().unwrap()).unwrap();
        std::fs::write(&first, b"part").unwrap();
        models.look();
        assert!(models.rows()[0].partial);
        assert_eq!(models.rows()[0].state, State::NotInstalled);
        let in_phase = |phase| {
            let cancel = Arc::new(AtomicBool::new(false));
            lock(&models.jobs).insert(entry.model.id, Job { phase, cancel });
        };
        in_phase(Phase::Installing(0.5));
        assert!(!models.rows()[0].partial);
        in_phase(Phase::Removing);
        assert!(models.rows()[0].busy && !models.rows()[0].partial && !models.rows()[1].busy);
        models.install(entry);
        assert!(is_busy(&lock(&models.jobs), entry.model.id));
        in_phase(Phase::Failed("stopped".to_owned()));
        assert!(models.rows()[0].partial);
        while woken.try_recv().is_ok() {}
        models.remove(entry);
        while first.exists() || models.rows()[0].busy {
            woken
                .recv_timeout(std::time::Duration::from_secs(2))
                .unwrap();
        }
        assert!(!models.rows()[0].partial);
        assert_eq!(models.rows()[0].state, State::NotInstalled);
        assert!(lock(&models.jobs).is_empty());
    }

    #[test]
    fn finishing_or_cancelling_an_install_refreshes_first_and_ignores_cancel_errors() {
        use soyeht_voice_models::InstallError::Fetch;
        let scratch = crate::cloud_providers::Scratch::new("finish-install");
        let slot: Arc<Mutex<Option<std::sync::Weak<VoiceModels>>>> = Arc::default();
        let seen: Arc<Mutex<Vec<bool>>> = Arc::default();
        let (slot_w, seen_w, entry) = (Arc::clone(&slot), Arc::clone(&seen), &ENTRIES[0]);
        let wake = Arc::new(move || {
            if let Some(m) = lock(&slot_w).as_ref().and_then(std::sync::Weak::upgrade) {
                lock(&seen_w).push(lock(&m.jobs).contains_key(entry.model.id));
            }
        });
        let models = VoiceModels::over(&scratch.0, wake);
        *lock(&slot) = Some(Arc::downgrade(&models));
        let start = |cancelled| {
            let cancel = Arc::new(AtomicBool::new(cancelled));
            let phase = Phase::Installing(0.5);
            lock(&models.jobs).insert(
                entry.model.id,
                Job {
                    phase,
                    cancel: Arc::clone(&cancel),
                },
            );
            lock(&seen).clear();
            cancel
        };
        models.finish_install(entry.model.id, Ok(()), &start(false));
        assert_eq!(*lock(&seen), [true, false]);
        models.finish_install(entry.model.id, Err(Fetch), &start(true));
        assert_eq!(*lock(&seen), [true, false]);
        assert_eq!(models.rows()[0].state, State::NotInstalled);
        models.run_install(entry.model, &start(true));
        assert_eq!(*lock(&seen), [true, false]);
        models.finish_install(entry.model.id, Err(Fetch), &start(false));
        assert!(matches!(models.rows()[0].state, State::Failed(_)));
    }
}
