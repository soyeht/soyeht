//! The ONNX Runtime row of the Voice panel: the one file every local model runs on, which the first
//! model install brings and the avatar build reads too (ADR 0166, section 8). It is its own row so the
//! person can see it, repair it and take it away: its state is what `soyeht_onnx_runtime` says of the
//! folder (a light check never reads the library; the look on a thread of its own hashes it), its
//! install is the crate's own (`install`, with the share done), and its removal says what stops
//! working and waits for a second press.
//!
//! A model install and a runtime install never run together: both write the runtime's folder.

use super::{ENTRIES, Phase, VoiceModels, lock};
use soyeht_onnx_runtime::LoadError;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// How the runtime stands.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Standing {
    /// No runtime is pinned for this system.
    Unsupported,
    NotInstalled,
    Installed,
    /// What is in the runtime's folder will not load, in the loader's own sentence. An install repairs
    /// it: it takes out what does not belong, and fetches the runtime again only when it must.
    Repair(&'static str),
    /// The share of the download done, 0 to 1.
    Installing(f32),
    /// The install ended with this reason, in words for the person.
    Failed(String),
}

/// What the panel draws for the runtime.
pub(crate) struct RuntimeRow {
    pub(crate) standing: Standing,
    /// What it says before the person agrees: the size and where it comes from.
    pub(crate) offer: String,
    pub(crate) license: &'static str,
    /// A model install runs, so the runtime's own waits.
    pub(crate) busy: bool,
    /// Set after the first press of Remove: what will stop working, until the second press or a Keep.
    pub(crate) removal_asked: Option<String>,
    /// Why the last removal failed, until the next change.
    pub(crate) removal_failure: Option<String>,
}

enum Job {
    Installing(f32),
    Removing,
    Failed(String),
}

impl Job {
    fn runs(&self) -> bool {
        !matches!(self, Self::Failed(_))
    }
}

/// The runtime of this device, as the panel and the install thread share it.
pub(crate) struct Runtime {
    models: PathBuf,
    /// What the last look at the folder found; none before the first look.
    looked: Mutex<Option<Result<(), LoadError>>>,
    job: Mutex<Option<Job>>,
    asked: Mutex<bool>,
    removal_failure: Mutex<Option<String>>,
}

/// What a look at the folder means for the person.
pub(crate) fn standing_of(looked: &Option<Result<(), LoadError>>) -> Standing {
    match looked {
        None | Some(Err(LoadError::Missing)) => Standing::NotInstalled,
        Some(Ok(())) => Standing::Installed,
        Some(Err(LoadError::Unsupported)) => Standing::Unsupported,
        Some(Err(other)) => Standing::Repair(other.sentence()),
    }
}

/// "about 17 MB": the size of the wheel an install fetches, as the models' sizes are said.
fn size_line(bytes: u64) -> String {
    format!("about {} MB", bytes.div_ceil(1 << 20))
}

impl Runtime {
    pub(super) fn new(models: PathBuf) -> Self {
        Self {
            models,
            looked: Mutex::new(None),
            job: Mutex::new(None),
            asked: Mutex::new(false),
            removal_failure: Mutex::new(None),
        }
    }

    /// Looks at the folder, reading the library whole to check it against its pin: a thread that may
    /// wait calls it.
    pub(super) fn look(&self) {
        let seen = soyeht_onnx_runtime::verified_library(&self.models).map(drop);
        self.record_look(seen);
    }

    fn record_look(&self, seen: Result<(), LoadError>) {
        let ok = seen.is_ok();
        *lock(&self.looked) = Some(seen);
        if ok {
            let mut job = lock(&self.job);
            if matches!(*job, Some(Job::Failed(_))) {
                *job = None;
            }
        }
    }

    pub(super) fn busy(&self) -> bool {
        lock(&self.job).as_ref().is_some_and(Job::runs)
    }

    /// Records that `job` starts, unless another one runs.
    fn begin(&self, job: Job) -> bool {
        let mut held = lock(&self.job);
        if held.as_ref().is_some_and(Job::runs) {
            return false;
        }
        *held = Some(job);
        true
    }

    fn removing(&self) -> bool {
        matches!(*lock(&self.job), Some(Job::Removing))
    }

    fn offer(&self) -> String {
        let Ok(pinned) = soyeht_onnx_runtime::pinned() else {
            return "Not available on this system.".to_owned();
        };
        format!(
            "Not installed. Downloads {} from {}.",
            size_line(pinned.download_bytes()),
            pinned.download_host()
        )
    }

    pub(super) fn standing(&self) -> Standing {
        match &*lock(&self.job) {
            Some(Job::Installing(fraction)) => Standing::Installing(*fraction),
            Some(Job::Failed(reason)) => Standing::Failed(reason.clone()),
            Some(Job::Removing) | None => standing_of(&lock(&self.looked)),
        }
    }
}

impl VoiceModels {
    /// The runtime as the panel draws it now: from the last look and the running jobs, reading no disk.
    pub(crate) fn runtime_row(&self) -> RuntimeRow {
        let runtime = &self.runtime_card;
        let asked = *lock(&runtime.asked);
        RuntimeRow {
            standing: runtime.standing(),
            offer: runtime.offer(),
            license: soyeht_onnx_runtime::license(),
            busy: self.model_install_runs() || runtime.removing(),
            removal_asked: asked.then(|| self.what_stops_without_the_runtime()),
            removal_failure: lock(&runtime.removal_failure).clone(),
        }
    }

    fn model_install_runs(&self) -> bool {
        lock(&self.jobs)
            .values()
            .any(|job| matches!(job.phase, Phase::Installing(_)))
    }

    /// What stops working when the runtime is taken away: the installed models run on it, and so does the
    /// avatar build.
    fn what_stops_without_the_runtime(&self) -> String {
        let installed = lock(&self.installed);
        let names: Vec<String> = ENTRIES
            .iter()
            .filter(|entry| installed.contains(entry.model.id))
            .map(|entry| format!("{} \u{b7} {}", entry.role.label(), entry.model.name))
            .collect();
        if names.is_empty() {
            "Removing it stops the avatar build until it is installed again.".to_owned()
        } else {
            format!(
                "Removing it stops {} and the avatar build until it is installed again.",
                names.join(", ")
            )
        }
    }

    /// Starts to install the runtime: a press of its Install (or Retry) button. It waits while a model
    /// installs, and does nothing while it installs itself.
    pub(crate) fn install_runtime(self: &Arc<Self>) {
        if self.model_install_runs() {
            return;
        }
        if !self.runtime_card.begin(Job::Installing(0.0)) {
            return;
        }
        lock(&self.runtime_card.removal_failure).take();
        (self.wake)();
        let models = Arc::clone(self);
        super::spawn("soyeht-voice-runtime-install", move || {
            models.run_runtime_install()
        });
    }

    fn run_runtime_install(&self) {
        let result = soyeht_onnx_runtime::install(&self.runtime_card.models, &mut |share| {
            if let Some(Job::Installing(fraction)) = lock(&self.runtime_card.job).as_mut() {
                *fraction = share.clamp(0.0, 1.0) as f32;
            }
            (self.wake)();
        });
        match result {
            Ok(()) => {
                self.look();
                lock(&self.runtime_card.job).take();
                (self.wake)();
            }
            Err(error) => {
                soyeht_platform::log::failure("voice.runtime_install_failed", &error);
                *lock(&self.runtime_card.job) = Some(Job::Failed(error.to_string()));
                (self.wake)();
            }
        }
    }

    /// A press of Remove: the first says what will stop working, the second takes the runtime off the
    /// disk, after letting go of the models that run on it. Refused while a model install runs.
    pub(crate) fn remove_runtime(self: &Arc<Self>) {
        if self.model_install_runs() || self.runtime_card.busy() {
            return;
        }
        {
            let mut asked = lock(&self.runtime_card.asked);
            if !*asked {
                *asked = true;
                (self.wake)();
                return;
            }
            if !self.runtime_card.begin(Job::Removing) {
                return;
            }
            *asked = false;
        }
        let models = Arc::clone(self);
        super::spawn("soyeht-voice-runtime-remove", move || {
            models.catalogue().release();
            match soyeht_onnx_runtime::remove(&models.runtime_card.models) {
                Ok(()) => {
                    lock(&models.runtime_card.removal_failure).take();
                }
                Err(error) => {
                    soyeht_platform::log::failure("voice.runtime_remove_failed", &error);
                    *lock(&models.runtime_card.removal_failure) =
                        Some("The files could not be removed.".to_owned());
                }
            }
            models.look();
            lock(&models.runtime_card.job).take();
            (models.wake)();
        });
    }

    /// A press of Keep, after Remove asked: nothing is removed.
    pub(crate) fn keep_runtime(&self) {
        *lock(&self.runtime_card.asked) = false;
        (self.wake)();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voice_models::Job as ModelJob;
    use std::sync::atomic::AtomicBool;
    use std::time::Duration;

    fn models(name: &str) -> (Arc<VoiceModels>, PathBuf) {
        let data =
            std::env::temp_dir().join(format!("soyeht-runtime-row-{name}-{}", std::process::id()));
        drop(std::fs::remove_dir_all(&data));
        (
            VoiceModels::over(&data, Arc::new(|| {})),
            data.join("models"),
        )
    }

    fn until(mut done: impl FnMut() -> bool) -> bool {
        (0..500).any(|_| {
            std::thread::sleep(Duration::from_millis(10));
            done()
        })
    }

    #[test]
    fn a_look_at_the_folder_is_a_standing_the_person_can_read() {
        assert_eq!(standing_of(&None), Standing::NotInstalled);
        assert_eq!(
            standing_of(&Some(Err(LoadError::Missing))),
            Standing::NotInstalled
        );
        assert_eq!(standing_of(&Some(Ok(()))), Standing::Installed);
        assert_eq!(
            standing_of(&Some(Err(LoadError::Unsupported))),
            Standing::Unsupported
        );
        assert_eq!(
            standing_of(&Some(Err(LoadError::Stray))),
            Standing::Repair(LoadError::Stray.sentence())
        );
        assert_eq!(
            standing_of(&Some(Err(LoadError::Changed))),
            Standing::Repair(LoadError::Changed.sentence())
        );
    }

    #[test]
    fn a_stray_file_in_the_runtime_folder_shows_the_loaders_sentence_to_repair_with_install() {
        let (models, root) = models("stray");
        let folder = soyeht_onnx_runtime::folder(&root);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("planted.so"), b"not the runtime").unwrap();
        models.runtime_card.look();
        let row = models.runtime_row();
        assert_eq!(row.standing, Standing::Repair(LoadError::Stray.sentence()));
        // The row says where the runtime comes from and how big it is, and its licence.
        assert!(row.offer.starts_with("Not installed. Downloads about "));
        assert!(
            row.offer.ends_with(" MB from files.pythonhosted.org."),
            "{}",
            row.offer
        );
        assert_eq!(row.license, "MIT");
        assert!(!row.busy && row.removal_asked.is_none());
    }

    #[test]
    fn removing_the_runtime_says_what_stops_and_takes_it_off_the_disk_on_the_second_press() {
        let (models, root) = models("remove");
        let folder = soyeht_onnx_runtime::folder(&root);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("file"), b"x").unwrap();
        lock(&models.installed).extend([ENTRIES[0].model.id, ENTRIES[1].model.id]);
        models.remove_runtime();
        let asked = models.runtime_row().removal_asked.unwrap();
        assert_eq!(
            asked,
            "Removing it stops Hearing \u{b7} Whisper (small), Voice \u{b7} Kokoro (English) and the avatar build until it is installed again."
        );
        assert!(folder.exists(), "the first press removes nothing");
        // Keep: nothing is asked any more, and the runtime stays.
        models.keep_runtime();
        assert!(models.runtime_row().removal_asked.is_none() && folder.exists());
        models.remove_runtime();
        models.remove_runtime();
        assert!(until(|| !folder.exists()), "the second press removes it");
        assert!(until(|| !models.runtime_row().busy
            && models.runtime_row().standing == Standing::NotInstalled));
        // With no model installed, the avatar build is what stops.
        lock(&models.installed).clear();
        models.remove_runtime();
        assert_eq!(
            models.runtime_row().removal_asked.unwrap(),
            "Removing it stops the avatar build until it is installed again."
        );
    }

    #[test]
    fn the_runtime_and_a_model_never_install_together() {
        let (models, _) = models("exclusive");
        // A model install runs: the runtime's Install does nothing, and its row says it waits.
        lock(&models.jobs).insert(
            ENTRIES[0].model.id,
            ModelJob {
                phase: Phase::Installing(0.2),
                cancel: Arc::new(AtomicBool::new(false)),
            },
        );
        models.install_runtime();
        assert!(!models.runtime_card.busy() && models.runtime_row().busy);
        // Nor is the runtime taken from under it, not even by the second press of Remove.
        *lock(&models.runtime_card.asked) = true;
        models.remove_runtime();
        assert!(models.runtime_row().removal_asked.is_some());
        // While the runtime is not installed yet, a second model also waits instead of racing it.
        assert!(models.rows()[1].busy);
        models.install(&ENTRIES[1]);
        assert_eq!(lock(&models.jobs).len(), 1);
        // The other way round: a runtime install runs, and every model's row says it waits.
        lock(&models.jobs).clear();
        *lock(&models.runtime_card.job) = Some(Job::Installing(0.5));
        assert!(models.rows().iter().all(|row| row.busy));
        models.install(&ENTRIES[1]);
        assert!(lock(&models.jobs).is_empty());
        assert_eq!(models.runtime_row().standing, Standing::Installing(0.5));
        // A runtime removal also blocks model installs, runtime installs and another removal.
        models.keep_runtime();
        *lock(&models.runtime_card.job) = Some(Job::Removing);
        assert!(models.rows().iter().all(|row| row.busy) && models.runtime_row().busy);
        models.install(&ENTRIES[1]);
        assert!(lock(&models.jobs).is_empty());
        models.install_runtime();
        assert!(models.runtime_card.removing());
        models.remove_runtime();
        assert!(models.runtime_row().removal_asked.is_none());
    }

    #[test]
    fn a_verified_look_or_removal_clears_a_stale_runtime_install_failure() {
        let (models, _) = models("stale-failure");
        *lock(&models.runtime_card.job) = Some(Job::Failed("network dropped".to_owned()));
        assert_eq!(
            models.runtime_row().standing,
            Standing::Failed("network dropped".to_owned())
        );
        models.runtime_card.record_look(Err(LoadError::Missing));
        assert!(matches!(models.runtime_row().standing, Standing::Failed(_)));
        models.runtime_card.record_look(Ok(()));
        assert_eq!(models.runtime_row().standing, Standing::Installed);
        let job = ModelJob {
            phase: Phase::Installing(0.2),
            cancel: Arc::new(AtomicBool::new(false)),
        };
        lock(&models.jobs).insert(ENTRIES[0].model.id, job);
        assert!(!models.rows()[1].busy);
        lock(&models.jobs).clear();
        *lock(&models.runtime_card.job) = Some(Job::Failed("network dropped".to_owned()));
        models.remove_runtime();
        models.remove_runtime();
        assert!(until(|| !models.runtime_row().busy
            && models.runtime_row().standing == Standing::NotInstalled));
    }
}
