//! The files of the voice models on disk, and the person's choice to have them. Nothing is
//! downloaded before the person asks: `install` is the only thing that fetches, and every file it
//! keeps has the size and the SHA-256 that `catalogue` pins. An installed model loads from disk with
//! no network. The ONNX Runtime they run on is `soyeht-onnx-runtime`'s, kept in a folder of the
//! store's root (the models folder of the data directory), where the avatar build finds it too.

use crate::catalogue::{PinnedFile, PinnedModel};
use soyeht_onnx_runtime::{Curl, Fetch, download};
pub use soyeht_onnx_runtime::{InstallError, REDIRECTS};
use soyeht_platform::fs::{FileLock, WriteMode, try_lock_file, write_atomic};
use std::fs::{File, OpenOptions};
use std::path::PathBuf;
use std::time::Duration;

/// The runtime that the first install fetches too: where it comes from and how many bytes it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeDownload {
    pub host: String,
    pub bytes: u64,
}

/// What the person is told when an install fails: what failed and what they can check, as the
/// Mac's dictation panel says a download that failed. The panel's own Retry button follows the
/// sentence. The text of `InstallError` itself is shared with the avatar build's command line, which
/// names a file and not a model; this one is the person's, and holds no path or address.
pub fn install_failure_text(error: InstallError) -> String {
    match error {
        InstallError::Unsupported => "This system has no voice model to install.".to_owned(),
        InstallError::Fetch => "The download did not finish: the computer is offline, or the server could not be reached. Check your internet connection and try again.".to_owned(),
        InstallError::Status(code) => format!(
            "The download server did not give the file (HTTP {code}). Try again in a few minutes."
        ),
        InstallError::Mismatch => "The downloaded file is not the one expected, so it was not kept. Try again.".to_owned(),
        InstallError::Write => "The download could not be saved. Check that the disk has free space and try again.".to_owned(),
    }
}

/// The voice models of one person, kept under `root`.
pub struct VoiceModelStore {
    root: PathBuf,
}

impl VoiceModelStore {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    /// The folder for what the providers send out and must not leave behind: the recordings. It is
    /// the app's own, beside the models, and not a temporary folder another user could prepare.
    pub fn upload_folder(&self) -> PathBuf {
        self.root.join("uploads")
    }

    /// The file the runtime loads: the first of the model's files.
    pub fn model_path(&self, model: &PinnedModel) -> PathBuf {
        self.file_path(model, 0)
    }

    /// Where the install keeps the `index`th file of the model: its pinned name in the model's
    /// folder. An index past the files is the folder itself.
    pub fn file_path(&self, model: &PinnedModel, index: usize) -> PathBuf {
        let folder = self.root.join(model.directory);
        model
            .files
            .get(index)
            .map_or(folder.clone(), |file| folder.join(file.name))
    }

    /// Every file of the model is on disk with the size that is pinned (each one's checksum was
    /// checked when it was fetched).
    pub fn is_installed(&self, model: &PinnedModel) -> bool {
        model
            .files
            .iter()
            .enumerate()
            .all(|(index, file)| has_size(&self.file_path(model, index), file.size))
    }

    /// Whether any file of the model is on disk (whole or left by an unfinished install).
    pub fn has_files(&self, model: &PinnedModel) -> bool {
        std::fs::read_dir(self.root.join(model.directory))
            .is_ok_and(|mut entries| entries.next().is_some())
    }

    /// The store's root: the models folder, which also holds the ONNX Runtime.
    pub(crate) fn root(&self) -> &std::path::Path {
        &self.root
    }

    /// The runtime's library, which the loader opens, when it is installed.
    pub fn runtime_library(&self) -> Option<PathBuf> {
        soyeht_onnx_runtime::installed_library(&self.root)
    }

    /// What an install still has to fetch for the models to run: the runtime, when it is not on disk
    /// and this system has one pinned.
    pub fn runtime_download(&self) -> Option<RuntimeDownload> {
        if self.runtime_library().is_some() {
            return None;
        }
        // A system with no pinned runtime has nothing to fetch for one.
        let Ok(pinned) = soyeht_onnx_runtime::pinned() else {
            return None;
        };
        Some(RuntimeDownload {
            host: pinned.download_host().to_owned(),
            bytes: pinned.download_bytes(),
        })
    }

    /// Fetches the model's files and keeps each only if it is the pinned one. `report` gets the
    /// share of the bytes done, before the first file and after each.
    pub fn install(
        &self,
        model: &PinnedModel,
        report: &mut dyn FnMut(f64),
    ) -> Result<(), InstallError> {
        self.install_until(model, report, &|| false)
    }

    /// As `install`, checking `cancelled` before each file and stopping without error when it
    /// returns true (leaving files already kept on disk).
    pub fn install_until(
        &self,
        model: &PinnedModel,
        report: &mut dyn FnMut(f64),
        cancelled: &dyn Fn() -> bool,
    ) -> Result<(), InstallError> {
        self.install_unless(&Curl, model, report, cancelled)
    }

    fn install_unless(
        &self,
        fetch: &dyn Fetch,
        model: &PinnedModel,
        report: &mut dyn FnMut(f64),
        cancelled: &dyn Fn() -> bool,
    ) -> Result<(), InstallError> {
        if cancelled() {
            return Ok(());
        }
        let Some(_lock) = InstallLock::acquire(&self.root, model.directory, cancelled)
            .map_err(|_| InstallError::Write)?
        else {
            return Ok(());
        };
        report(0.0);
        let total: u64 = model.files.iter().map(|file| file.size).sum();
        let mut done = 0;
        for (index, file) in model.files.iter().enumerate() {
            if cancelled() {
                return Ok(());
            }
            let path = self.file_path(model, index);
            if !has_pinned_file(&path, file) {
                write(&path, &download_file(fetch, file)?)?;
            }
            if cancelled() {
                return Ok(());
            }
            done += file.size;
            report(done as f64 / total.max(1) as f64);
        }
        Ok(())
    }

    /// Fetches the ONNX Runtime wheel of this system, checks it, and keeps the library, its license
    /// and its notices out of it.
    pub fn install_runtime(&self, report: &mut dyn FnMut(f64)) -> Result<(), InstallError> {
        soyeht_onnx_runtime::install(&self.root, report)
    }

    /// Takes the model off the disk.
    pub fn remove(&self, model: &PinnedModel) -> std::io::Result<()> {
        let _lock = InstallLock::acquire(&self.root, model.directory, &|| false)?;
        remove_folder(&self.root.join(model.directory))
    }
}

const LOCK_RETRY: Duration = Duration::from_millis(25);

/// Serializes concurrent installs and removals of one model; a second caller waits for the first.
struct InstallLock {
    _file: Option<File>,
}

impl InstallLock {
    fn acquire(
        root: &std::path::Path,
        directory: &str,
        cancelled: &dyn Fn() -> bool,
    ) -> std::io::Result<Option<Self>> {
        std::fs::create_dir_all(root)?;
        let file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.join(format!("{directory}.lock")))?;
        loop {
            match try_lock_file(&file)? {
                FileLock::Taken => return Ok(Some(Self { _file: Some(file) })),
                FileLock::Unsupported => return Ok(Some(Self { _file: None })),
                FileLock::Held if cancelled() => return Ok(None),
                FileLock::Held => std::thread::sleep(LOCK_RETRY),
            }
        }
    }
}

struct LocalFile<'a>(&'a std::path::Path);

impl Fetch for LocalFile<'_> {
    fn get(&self, _: &str, _: usize) -> Result<Vec<u8>, InstallError> {
        std::fs::read(self.0).map_err(|_| InstallError::Mismatch)
    }
}

fn has_size(path: &std::path::Path, size: u64) -> bool {
    std::fs::metadata(path).is_ok_and(|metadata| metadata.is_file() && metadata.len() == size)
}

fn has_pinned_file(path: &std::path::Path, file: &PinnedFile) -> bool {
    has_size(path, file.size)
        && download(&LocalFile(path), file.url, file.size, file.sha256).is_ok()
}

fn remove_folder(folder: &std::path::Path) -> std::io::Result<()> {
    match std::fs::remove_dir_all(folder) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

fn download_file(fetch: &dyn Fetch, file: &PinnedFile) -> Result<Vec<u8>, InstallError> {
    download(fetch, file.url, file.size, file.sha256)
}

fn write(path: &std::path::Path, bytes: &[u8]) -> Result<(), InstallError> {
    let folder = path.parent().ok_or(InstallError::Write)?;
    std::fs::create_dir_all(folder).map_err(|_| InstallError::Write)?;
    write_atomic(path, bytes, WriteMode::KeepPermissions).map_err(|_| InstallError::Write)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// "abc", whose SHA-256 is the one every test of a hash starts from.
    const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    fn model() -> PinnedModel {
        PinnedModel {
            id: "t",
            name: "Test",
            directory: "test-1",
            license: "MIT",
            license_url: "https://example.test/license",
            commercial_use: true,
            size_description: "tiny",
            files: &[PinnedFile {
                name: "m.onnx",
                url: "https://example.test/m.onnx",
                size: 3,
                sha256: ABC,
            }],
        }
    }

    /// Serves one answer and counts the requests.
    struct Server {
        answer: Result<Vec<u8>, InstallError>,
        requests: RefCell<Vec<(String, usize)>>,
    }

    impl Server {
        fn serving(bytes: &[u8]) -> Self {
            Self {
                answer: Ok(bytes.to_vec()),
                requests: RefCell::new(Vec::new()),
            }
        }
    }

    impl Fetch for Server {
        fn get(&self, url: &str, limit: usize) -> Result<Vec<u8>, InstallError> {
            self.requests.borrow_mut().push((url.to_owned(), limit));
            self.answer.clone()
        }
    }

    impl VoiceModelStore {
        fn install_from(
            &self,
            fetch: &dyn Fetch,
            model: &PinnedModel,
            report: &mut dyn FnMut(f64),
        ) -> Result<(), InstallError> {
            self.install_unless(fetch, model, report, &|| false)
        }
    }

    fn scratch(name: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("soyeht-voice-models-{name}-{}", std::process::id()));
        drop(std::fs::remove_dir_all(&path));
        path
    }

    #[test]
    fn the_pinned_file_is_kept_and_a_second_install_fetches_nothing() {
        let store = VoiceModelStore::new(scratch("keep"));
        let server = Server::serving(b"abc");
        let mut shares = Vec::new();
        assert!(!store.is_installed(&model()));
        store
            .install_from(&server, &model(), &mut |share| shares.push(share))
            .unwrap();
        assert!(store.is_installed(&model()));
        assert_eq!(std::fs::read(store.model_path(&model())).unwrap(), b"abc");
        assert_eq!(shares, [0.0, 1.0]);
        // The limit is the pinned size and a byte: a file that is too long is not kept in memory.
        assert_eq!(server.requests.borrow()[0].1, 3 + 1);
        store.install_from(&server, &model(), &mut |_| {}).unwrap();
        assert_eq!(server.requests.borrow().len(), 1);
        store.remove(&model()).unwrap();
        assert!(!store.is_installed(&model()));
        assert!(!store.has_files(&model()));
        store.remove(&model()).unwrap();
    }

    fn pair() -> PinnedModel {
        PinnedModel {
            files: &[
                PinnedFile {
                    name: "a.bin",
                    url: "https://example.test/a.bin",
                    size: 3,
                    sha256: ABC,
                },
                PinnedFile {
                    name: "b.bin",
                    url: "https://example.test/b.bin",
                    size: 3,
                    sha256: ABC,
                },
            ],
            ..model()
        }
    }

    struct PausingFetch {
        pause_on: usize,
        requests: std::sync::atomic::AtomicUsize,
        started: std::sync::mpsc::Sender<()>,
        release: std::sync::Mutex<std::sync::mpsc::Receiver<()>>,
    }

    impl PausingFetch {
        fn on(
            pause_on: usize,
        ) -> (
            std::sync::Arc<Self>,
            std::sync::mpsc::Receiver<()>,
            std::sync::mpsc::Sender<()>,
        ) {
            let (started_tx, started_rx) = std::sync::mpsc::channel();
            let (release_tx, release_rx) = std::sync::mpsc::channel();
            let fetch = std::sync::Arc::new(Self {
                pause_on,
                requests: std::sync::atomic::AtomicUsize::new(0),
                started: started_tx,
                release: std::sync::Mutex::new(release_rx),
            });
            (fetch, started_rx, release_tx)
        }
    }

    impl Fetch for PausingFetch {
        fn get(&self, _: &str, _: usize) -> Result<Vec<u8>, InstallError> {
            let n = self
                .requests
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if n == self.pause_on {
                self.started.send(()).unwrap();
                self.release
                    .lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(2))
                    .unwrap();
            }
            Ok(b"abc".to_vec())
        }
    }

    #[test]
    fn a_partial_multi_file_install_reports_files_on_disk_and_resumes_from_them() {
        let store = VoiceModelStore::new(scratch("partial"));
        let pair = pair();
        assert!(!store.has_files(&pair));
        let first = store.file_path(&pair, 0);
        std::fs::create_dir_all(first.parent().unwrap()).unwrap();
        std::fs::write(&first, b"abc").unwrap();
        assert!(!store.is_installed(&pair) && store.has_files(&pair));
        let server = Server::serving(b"abc");
        store.install_from(&server, &pair, &mut |_| {}).unwrap();
        assert!(store.is_installed(&pair));
        assert_eq!(server.requests.borrow().len(), 1);
    }

    #[test]
    fn a_file_that_is_not_the_pinned_one_is_not_kept() {
        let store = VoiceModelStore::new(scratch("mismatch"));
        // The right size and another content, and the right content with a byte more.
        for served in [&b"abd"[..], &b"abcd"[..], &b""[..]] {
            let server = Server::serving(served);
            assert_eq!(
                store.install_from(&server, &model(), &mut |_| {}),
                Err(InstallError::Mismatch)
            );
            assert!(!store.is_installed(&model()));
        }
    }

    #[test]
    fn a_model_is_removed_on_its_own_the_runtime_stays_and_what_is_not_there_is_no_error() {
        let store = VoiceModelStore::new(scratch("remove"));
        let server = Server::serving(b"abc");
        store.install_from(&server, &model(), &mut |_| {}).unwrap();
        let runtime = soyeht_onnx_runtime::folder(&store.root);
        std::fs::create_dir_all(&runtime).unwrap();
        store.remove(&model()).unwrap();
        assert!(!store.is_installed(&model()) && runtime.exists());
        store.remove(&model()).unwrap();
    }

    #[test]
    fn each_failure_of_an_install_says_what_failed_and_what_the_person_can_do() {
        let errors = [
            InstallError::Fetch,
            InstallError::Status(503),
            InstallError::Mismatch,
            InstallError::Write,
        ];
        let texts: Vec<String> = errors.into_iter().map(install_failure_text).collect();
        assert!(texts[0].contains("offline") && texts[0].contains("internet connection"));
        assert!(texts[1].contains("HTTP 503") && texts[1].contains("Try again"));
        assert!(texts[2].contains("not kept") && texts[2].contains("Try again"));
        assert!(texts[3].contains("free space"));
        for text in texts {
            assert!(
                !text.contains(['/', '\\']),
                "a path or an address in {text}"
            );
        }
    }

    #[test]
    fn a_reinstall_replaces_a_file_with_the_right_size_and_wrong_content() {
        let store = VoiceModelStore::new(scratch("corrupt"));
        let path = store.model_path(&model());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"abd").unwrap();
        // `is_installed` stays cheap (size only).
        assert!(store.is_installed(&model()));
        let server = Server::serving(b"abc");
        store.install_from(&server, &model(), &mut |_| {}).unwrap();
        assert_eq!(server.requests.borrow().len(), 1);
        assert_eq!(std::fs::read(&path).unwrap(), b"abc");
    }

    fn spawn_paused_install(
        root: &std::path::Path,
        target: PinnedModel,
        pause_on: usize,
    ) -> (
        std::sync::Arc<PausingFetch>,
        std::sync::mpsc::Sender<()>,
        std::thread::JoinHandle<Result<(), InstallError>>,
    ) {
        let (fetch, started_rx, release_tx) = PausingFetch::on(pause_on);
        let (root_a, fetch_a) = (root.to_path_buf(), std::sync::Arc::clone(&fetch));
        let handle = std::thread::spawn(move || {
            VoiceModelStore::new(root_a).install_from(fetch_a.as_ref(), &target, &mut |_| {})
        });
        started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        (fetch, release_tx, handle)
    }

    #[test]
    fn two_concurrent_installs_of_one_model_fetch_it_once() {
        use std::sync::{Arc, atomic::Ordering};

        let root = scratch("concurrent");
        let (fetch, release_tx, first) = spawn_paused_install(&root, model(), 0);

        let (root_b, fetch_b) = (root.clone(), Arc::clone(&fetch));
        let second = std::thread::spawn(move || {
            VoiceModelStore::new(root_b).install_from(fetch_b.as_ref(), &model(), &mut |_| {})
        });
        std::thread::sleep(Duration::from_millis(60));
        release_tx.send(()).unwrap();

        first.join().unwrap().unwrap();
        second.join().unwrap().unwrap();
        assert_eq!(fetch.requests.load(Ordering::Relaxed), 1);
        assert!(VoiceModelStore::new(root).is_installed(&model()));
    }

    #[test]
    fn removing_during_a_multi_file_install_waits_and_leaves_no_partial_model() {
        use std::sync::mpsc;

        let root = scratch("concurrent-remove");
        let (_fetch, release_tx, install) = spawn_paused_install(&root, pair(), 1);

        let (removed_tx, removed_rx) = mpsc::channel();
        let root_b = root.clone();
        let remove = std::thread::spawn(move || {
            let result = VoiceModelStore::new(root_b).remove(&pair());
            removed_tx.send(()).unwrap();
            result
        });
        assert!(removed_rx.recv_timeout(Duration::from_millis(80)).is_err());
        release_tx.send(()).unwrap();

        install.join().unwrap().unwrap();
        remove.join().unwrap().unwrap();
        let store = VoiceModelStore::new(root);
        assert!(!store.is_installed(&pair()) && !store.has_files(&pair()));
    }

    #[test]
    fn cancelling_while_waiting_for_the_lock_returns_without_waiting_for_the_other_install() {
        use std::sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
            mpsc,
        };

        let root = scratch("cancel-lock");
        let (_fetch, release_tx, first) = spawn_paused_install(&root, model(), 0);

        let stop = Arc::new(AtomicBool::new(false));
        let (done_tx, done_rx) = mpsc::channel();
        let (root_b, stop_b) = (root.clone(), Arc::clone(&stop));
        let second = std::thread::spawn(move || {
            let mut shares = Vec::new();
            let result = VoiceModelStore::new(root_b).install_unless(
                &Server::serving(b"abc"),
                &model(),
                &mut |share| shares.push(share),
                &|| stop_b.load(Ordering::Relaxed),
            );
            done_tx.send(()).unwrap();
            (result, shares)
        });
        assert!(done_rx.recv_timeout(Duration::from_millis(60)).is_err());
        stop.store(true, Ordering::Relaxed);
        let returned_before_release = done_rx.recv_timeout(Duration::from_secs(30)).is_ok();
        release_tx.send(()).unwrap();

        first.join().unwrap().unwrap();
        let (second_result, shares) = second.join().unwrap();
        assert!(returned_before_release);
        assert!(second_result.is_ok());
        assert!(shares.is_empty());
    }

    #[test]
    fn cancelling_mid_file_does_not_report_progress_after_cancel() {
        use std::sync::atomic::{AtomicBool, Ordering};

        struct CancellingFetch<'a>(&'a AtomicBool);
        impl Fetch for CancellingFetch<'_> {
            fn get(&self, _: &str, _: usize) -> Result<Vec<u8>, InstallError> {
                self.0.store(true, Ordering::Relaxed);
                Ok(b"abc".to_vec())
            }
        }

        let store = VoiceModelStore::new(scratch("cancel-mid-file"));
        let stop = AtomicBool::new(false);
        let mut shares = Vec::new();
        store
            .install_unless(
                &CancellingFetch(&stop),
                &model(),
                &mut |share| shares.push(share),
                &|| stop.load(Ordering::Relaxed),
            )
            .unwrap();
        assert_eq!(shares, [0.0]);
        assert!(store.is_installed(&model()));
    }

    #[test]
    fn cancelling_between_files_stops_the_install_and_keeps_the_file_already_fetched() {
        use std::sync::atomic::{AtomicBool, Ordering};

        let store = VoiceModelStore::new(scratch("cancel-between"));
        let pair = pair();
        let server = Server::serving(b"abc");
        let stop = AtomicBool::new(false);
        store
            .install_unless(
                &server,
                &pair,
                &mut |share| {
                    if share > 0.0 {
                        stop.store(true, Ordering::Relaxed);
                    }
                },
                &|| stop.load(Ordering::Relaxed),
            )
            .unwrap();
        assert_eq!(server.requests.borrow().len(), 1);
        assert!(store.has_files(&pair) && !store.is_installed(&pair));
    }
}
