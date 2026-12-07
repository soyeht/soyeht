//! The files of the voice models on disk, and the person's choice to have them. Nothing is
//! downloaded before the person asks: `install` is the only thing that fetches, and every file it
//! keeps has the size and the SHA-256 that `catalogue` pins. An installed model loads from disk with
//! no network.

use crate::catalogue::{
    PinnedFile, PinnedModel, PinnedRuntime, RUNTIME, RUNTIME_DIRECTORY, WheelEntry,
};
use sha2::{Digest, Sha256};
use soyeht_platform::fs::{WriteMode, write_atomic};
use soyeht_process::curl::{self, Request};
use std::io::Read;
use std::path::PathBuf;
use std::time::Duration;

/// How long a download may take: two minutes and, for each 256 KiB of the file, a second (a
/// connection of two megabits at the least), as in the cloud requests' deadline; and how many
/// redirects it may follow (the model host sends the file from another address).
const DOWNLOAD_BASE_SECONDS: u64 = 120;
const DOWNLOAD_BYTES_PER_SECOND: u64 = 256 << 10;
const REDIRECTS: u32 = 5;
/// What a download may hold beyond the size it is pinned to, so a file that is too long is refused
/// and not kept in memory.
const SLACK: usize = 4_096;

/// Why a model did not install.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallError {
    /// This system has no pinned file to install (the runtime of a system the app does not run on).
    Unsupported,
    /// The file could not be fetched: no network, a refusal, a limit.
    Fetch,
    /// The host answered with this status.
    Status(u16),
    /// The file is not the one that is pinned, so it was not kept.
    Mismatch,
    /// The file could not be written.
    Write,
}

impl InstallError {
    pub fn kind(self) -> &'static str {
        match self {
            Self::Unsupported => "unsupported",
            Self::Fetch => "fetch",
            Self::Status(_) => "status",
            Self::Mismatch => "mismatch",
            Self::Write => "write",
        }
    }
}

impl std::fmt::Display for InstallError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsupported => formatter.write_str("This system has no voice model to install."),
            Self::Fetch => formatter.write_str("The voice model could not be fetched."),
            Self::Status(code) => {
                write!(
                    formatter,
                    "The voice model could not be fetched (HTTP {code})."
                )
            }
            Self::Mismatch => formatter
                .write_str("The voice model file is not the one expected, so it was not kept."),
            Self::Write => formatter.write_str("The voice model could not be saved."),
        }
    }
}

impl std::error::Error for InstallError {}

impl soyeht_platform::log::Failure for InstallError {
    fn failure_kind(&self) -> String {
        self.kind().to_owned()
    }
}

/// Where the files come from.
pub(crate) trait Fetch {
    /// The bytes at `url`, at most `limit` of them.
    fn get(&self, url: &str, limit: usize) -> Result<Vec<u8>, InstallError>;
}

/// The system's `curl` through the bounded runner (HTTPS only).
pub(crate) struct Curl;

impl Fetch for Curl {
    fn get(&self, url: &str, limit: usize) -> Result<Vec<u8>, InstallError> {
        let response = Request::new(url)
            .map_err(|_| InstallError::Fetch)?
            .https_only()
            .follow_redirects(REDIRECTS)
            .send(
                &curl::system_program(),
                Duration::from_secs(download_seconds(limit)),
                limit,
            )
            .map_err(|_| InstallError::Fetch)?;
        if response.status == 200 {
            Ok(response.body)
        } else {
            Err(InstallError::Status(response.status))
        }
    }
}

/// The time a download of at most `limit` bytes may take.
fn download_seconds(limit: usize) -> u64 {
    DOWNLOAD_BASE_SECONDS
        .saturating_add(u64::try_from(limit).unwrap_or(u64::MAX) / DOWNLOAD_BYTES_PER_SECOND)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn is_what_pinned(bytes: &[u8], size: u64, sha256: &str) -> bool {
    u64::try_from(bytes.len()).is_ok_and(|length| length == size)
        && hex(&Sha256::digest(bytes)) == sha256
}

/// The wheel's entry `path`, at most `size` bytes of it.
fn entry_of(wheel: &[u8], path: &str, size: u64) -> Result<Vec<u8>, InstallError> {
    let mut archive =
        zip::ZipArchive::new(std::io::Cursor::new(wheel)).map_err(|_| InstallError::Mismatch)?;
    let entry = archive.by_name(path).map_err(|_| InstallError::Mismatch)?;
    let mut bytes = Vec::new();
    // One byte more than pinned: a longer entry is caught by its size, and is not read whole.
    entry
        .take(size + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| InstallError::Mismatch)?;
    Ok(bytes)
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

    /// The runtime's library, which the loader opens, when it is installed.
    pub fn runtime_library(&self) -> Option<PathBuf> {
        self.library_of(&RUNTIME?)
    }

    fn library_of(&self, runtime: &PinnedRuntime) -> Option<PathBuf> {
        let path = self.runtime_path(&runtime.library);
        has_size(&path, runtime.library.size).then_some(path)
    }

    fn runtime_path(&self, entry: &WheelEntry) -> PathBuf {
        self.root.join(RUNTIME_DIRECTORY).join(entry.name)
    }

    /// Fetches the model's files and keeps each only if it is the pinned one. `report` gets the share
    /// of the bytes done, before the first file and after each.
    pub fn install(
        &self,
        model: &PinnedModel,
        report: &mut dyn FnMut(f64),
    ) -> Result<(), InstallError> {
        self.install_from(&Curl, model, report)
    }

    pub(crate) fn install_from(
        &self,
        fetch: &dyn Fetch,
        model: &PinnedModel,
        report: &mut dyn FnMut(f64),
    ) -> Result<(), InstallError> {
        report(0.0);
        let total: u64 = model.files.iter().map(|file| file.size).sum();
        let mut done = 0;
        for (index, file) in model.files.iter().enumerate() {
            let path = self.file_path(model, index);
            if !has_size(&path, file.size) {
                write(&path, &download(fetch, file)?)?;
            }
            done += file.size;
            report(done as f64 / total.max(1) as f64);
        }
        Ok(())
    }

    /// Fetches the ONNX Runtime wheel of this system, checks it, and keeps the library, its license
    /// and its notices out of it.
    pub fn install_runtime(&self, report: &mut dyn FnMut(f64)) -> Result<(), InstallError> {
        self.install_runtime_from(&Curl, RUNTIME.as_ref(), report)
    }

    pub(crate) fn install_runtime_from(
        &self,
        fetch: &dyn Fetch,
        runtime: Option<&PinnedRuntime>,
        report: &mut dyn FnMut(f64),
    ) -> Result<(), InstallError> {
        let runtime = runtime.ok_or(InstallError::Unsupported)?;
        report(0.0);
        if self.library_of(runtime).is_none() {
            let wheel = download(fetch, &runtime.wheel)?;
            for entry in std::iter::once(&runtime.library).chain(&runtime.notices) {
                let bytes = entry_of(&wheel, entry.path, entry.size)?;
                if !is_what_pinned(&bytes, entry.size, entry.sha256) {
                    return Err(InstallError::Mismatch);
                }
                // The library goes last of the three: its presence is what says it is installed.
                write(&self.runtime_path(entry), &bytes)?;
            }
        }
        report(1.0);
        Ok(())
    }

    /// Takes the model off the disk.
    pub fn remove(&self, model: &PinnedModel) -> std::io::Result<()> {
        remove_folder(&self.root.join(model.directory))
    }

    pub fn remove_runtime(&self) -> std::io::Result<()> {
        remove_folder(&self.root.join(RUNTIME_DIRECTORY))
    }
}

fn has_size(path: &std::path::Path, size: u64) -> bool {
    std::fs::metadata(path).is_ok_and(|metadata| metadata.is_file() && metadata.len() == size)
}

fn remove_folder(folder: &std::path::Path) -> std::io::Result<()> {
    match std::fs::remove_dir_all(folder) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

fn download(fetch: &dyn Fetch, file: &PinnedFile) -> Result<Vec<u8>, InstallError> {
    let limit = usize::try_from(file.size).map_or(usize::MAX, |size| size.saturating_add(SLACK));
    let bytes = fetch.get(file.url, limit)?;
    if is_what_pinned(&bytes, file.size, file.sha256) {
        Ok(bytes)
    } else {
        Err(InstallError::Mismatch)
    }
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
    use std::io::Write as _;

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
        // The limit is the pinned size and a margin: a file that is too long is not kept in memory.
        assert_eq!(server.requests.borrow()[0].1, 3 + SLACK);
        store.install_from(&server, &model(), &mut |_| {}).unwrap();
        assert_eq!(server.requests.borrow().len(), 1);
        store.remove(&model()).unwrap();
        assert!(!store.is_installed(&model()));
        store.remove(&model()).unwrap();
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
    fn a_download_has_the_time_its_size_needs() {
        assert_eq!(download_seconds(0), 120);
        // A decoder of 157 MB gets about ten minutes more than a file of a few kilobytes.
        assert!((700..800).contains(&download_seconds(157_000_000 + SLACK)));
    }

    #[test]
    fn a_host_that_refuses_or_is_not_there_installs_nothing() {
        let store = VoiceModelStore::new(scratch("refused"));
        for error in [InstallError::Status(404), InstallError::Fetch] {
            let server = Server {
                answer: Err(error),
                requests: RefCell::new(Vec::new()),
            };
            assert_eq!(
                store.install_from(&server, &model(), &mut |_| {}),
                Err(error)
            );
        }
        assert!(!store.is_installed(&model()));
    }

    /// A wheel with the three files of a runtime, and what the catalogue would pin for it.
    fn wheel() -> (Vec<u8>, PinnedRuntime) {
        let files: [(&str, &[u8]); 3] = [
            ("onnxruntime/capi/libonnxruntime.so.1", b"abc"),
            ("onnxruntime/LICENSE", b"abc"),
            ("onnxruntime/ThirdPartyNotices.txt", b"abc"),
        ];
        let mut bytes = Vec::new();
        {
            let mut writer = zip::ZipWriter::new(std::io::Cursor::new(&mut bytes));
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            for (path, content) in files {
                writer.start_file(path, options).unwrap();
                writer.write_all(content).unwrap();
            }
            writer.start_file("onnxruntime/other.txt", options).unwrap();
            writer.write_all(b"not asked for").unwrap();
            writer.finish().unwrap();
        }
        let entry = |path, name| WheelEntry {
            path,
            name,
            size: 3,
            sha256: ABC,
        };
        let hash: &'static str = Box::leak(hex(&Sha256::digest(&bytes)).into_boxed_str());
        let runtime = PinnedRuntime {
            wheel: PinnedFile {
                name: "w.whl",
                url: "https://example.test/w.whl",
                size: bytes.len() as u64,
                sha256: hash,
            },
            library: entry(
                "onnxruntime/capi/libonnxruntime.so.1",
                "libonnxruntime.so.1",
            ),
            notices: [
                entry("onnxruntime/LICENSE", "LICENSE"),
                entry("onnxruntime/ThirdPartyNotices.txt", "ThirdPartyNotices.txt"),
            ],
        };
        (bytes, runtime)
    }

    fn install_runtime(
        store: &VoiceModelStore,
        server: &Server,
        runtime: &PinnedRuntime,
    ) -> Result<(), InstallError> {
        store.install_runtime_from(server, Some(runtime), &mut |_| {})
    }

    #[test]
    fn the_runtime_is_taken_out_of_its_wheel_with_its_license_and_nothing_else() {
        let (bytes, runtime) = wheel();
        let store = VoiceModelStore::new(scratch("runtime"));
        let server = Server::serving(&bytes);
        install_runtime(&store, &server, &runtime).unwrap();
        let folder = store.root.join(RUNTIME_DIRECTORY);
        let mut names: Vec<_> = std::fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(
            names,
            ["LICENSE", "ThirdPartyNotices.txt", "libonnxruntime.so.1"]
        );
        // The library is installed once it has its pinned size; the runtime that this system pins
        // is another file, so what answers is the one the test's own pin names.
        assert_eq!(
            store.library_of(&runtime),
            Some(folder.join("libonnxruntime.so.1"))
        );
        install_runtime(&store, &server, &runtime).unwrap();
        assert_eq!(server.requests.borrow().len(), 1);
        store.remove_runtime().unwrap();
        assert!(!folder.exists());
    }

    #[test]
    fn a_wheel_that_is_not_the_pinned_one_or_misses_an_entry_installs_nothing() {
        let (bytes, mut runtime) = wheel();
        let store = VoiceModelStore::new(scratch("badwheel"));
        let attempt = |served: &[u8], runtime: &PinnedRuntime| {
            store.install_runtime_from(&Server::serving(served), Some(runtime), &mut |_| {})
        };
        let mut changed = bytes.clone();
        changed[10] ^= 1;
        assert_eq!(attempt(&changed, &runtime), Err(InstallError::Mismatch));
        runtime.library.path = "onnxruntime/capi/missing.so";
        assert_eq!(attempt(&bytes, &runtime), Err(InstallError::Mismatch));
        runtime.library.path = "onnxruntime/capi/libonnxruntime.so.1";
        runtime.library.sha256 = "0".repeat(64).leak();
        assert_eq!(attempt(&bytes, &runtime), Err(InstallError::Mismatch));
        assert!(!store.root.join(RUNTIME_DIRECTORY).exists());
    }

    #[test]
    fn a_system_with_no_pinned_runtime_cannot_install_one() {
        let store = VoiceModelStore::new(scratch("none"));
        assert_eq!(
            store.install_runtime_from(&Server::serving(b""), None, &mut |_| {}),
            Err(InstallError::Unsupported)
        );
    }

    #[test]
    fn what_this_build_pins_is_well_formed() {
        let models = [
            crate::catalogue::SILERO_VAD,
            crate::catalogue::SMART_TURN,
            crate::speech_catalogue::WHISPER_SMALL,
            crate::speech_catalogue::KOKORO,
        ];
        for file in models.iter().flat_map(|model| model.files) {
            assert!(file.url.starts_with("https://"), "{}", file.name);
            assert_eq!(file.sha256.len(), 64, "{}", file.name);
            assert!(file.sha256.bytes().all(|byte| byte.is_ascii_hexdigit()));
            // The address names a commit, not a branch.
            assert!(!file.url.contains("/main/"), "{}", file.name);
            assert!(!file.url.contains("/master/"), "{}", file.name);
        }
        for model in &models {
            let mut names: Vec<_> = model.files.iter().map(|file| file.name).collect();
            names.sort_unstable();
            names.dedup();
            assert_eq!(names.len(), model.files.len(), "{}", model.id);
        }
        if let Some(runtime) = RUNTIME {
            assert!(
                runtime
                    .wheel
                    .url
                    .starts_with("https://files.pythonhosted.org/")
            );
            assert_eq!(runtime.wheel.sha256.len(), 64);
            for entry in std::iter::once(runtime.library).chain(runtime.notices) {
                assert_eq!(entry.sha256.len(), 64);
            }
        }
    }
}
