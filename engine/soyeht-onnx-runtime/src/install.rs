//! The opt-in download of the runtime, and of any file pinned by size and SHA-256. Nothing is
//! fetched before the person asks: `install` is the only thing here that fetches, and every file it
//! keeps has the size and the SHA-256 that the pins give.

use crate::{
    load::LoadError,
    pins::{Entry, Pinned, folder, held_with, is_pinned, pinned, remove_strays},
};
use soyeht_platform::{
    fs::{WriteMode, ensure_private_dir, write_atomic},
    log::Failure,
};
use soyeht_process::curl::{self, Request};
use std::{io::Read as _, path::Path, time::Duration};

/// How long a download may take: two minutes and, for each 256 KiB of the file, a second (a
/// connection of two megabits at the least); and how many redirects it may follow (the host of a
/// file sends it from another address).
const DOWNLOAD_BASE_SECONDS: u64 = 120;
const DOWNLOAD_BYTES_PER_SECOND: u64 = 256 << 10;
pub const REDIRECTS: u32 = 5;

/// Why a file did not install.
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
            Self::Unsupported => formatter.write_str("This system has nothing pinned to install."),
            Self::Fetch => formatter.write_str("The file could not be fetched."),
            Self::Status(code) => write!(formatter, "The file could not be fetched (HTTP {code})."),
            Self::Mismatch => {
                formatter.write_str("The file is not the one expected, so it was not kept.")
            }
            Self::Write => formatter.write_str("The file could not be saved."),
        }
    }
}

impl std::error::Error for InstallError {}

impl Failure for InstallError {
    fn failure_kind(&self) -> String {
        self.kind().to_owned()
    }
}

/// Where the files come from.
pub trait Fetch {
    /// The bytes at `url`, at most `limit` of them.
    fn get(&self, url: &str, limit: usize) -> Result<Vec<u8>, InstallError>;
}

/// The system's `curl` through the bounded runner (HTTPS only).
pub struct Curl;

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

/// The file at `url`, which must be exactly `size` bytes with this SHA-256. One byte more than
/// pinned is read, so a longer file is refused and not held in memory.
pub fn download(
    fetch: &dyn Fetch,
    url: &str,
    size: u64,
    sha256: &str,
) -> Result<Vec<u8>, InstallError> {
    let limit = usize::try_from(size).map_or(usize::MAX, |size| size.saturating_add(1));
    let bytes = fetch.get(url, limit)?;
    if is_pinned(&bytes, size, sha256) {
        Ok(bytes)
    } else {
        Err(InstallError::Mismatch)
    }
}

/// The wheel's entry `path`, at most `size` bytes of it.
fn entry_of(wheel: &[u8], entry: &Entry) -> Result<Vec<u8>, InstallError> {
    let mut archive =
        zip::ZipArchive::new(std::io::Cursor::new(wheel)).map_err(|_| InstallError::Mismatch)?;
    let file = archive
        .by_name(&entry.path)
        .map_err(|_| InstallError::Mismatch)?;
    let mut bytes = Vec::new();
    // One byte more than pinned: a longer entry is caught by its size, and is not read whole.
    file.take(entry.size + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| InstallError::Mismatch)?;
    Ok(bytes)
}

/// Fetches the runtime of this system into `models` unless it is installed, and keeps only what is
/// pinned. `report` gets the share done: 0 before and 1 after.
pub fn install(models: &Path, report: &mut dyn FnMut(f64)) -> Result<(), InstallError> {
    install_with(models, &Curl, pinned()?, report)
}

/// [`install`] from `fetch`, for the runtime `runtime` pins.
pub fn install_with(
    models: &Path,
    fetch: &dyn Fetch,
    runtime: &Pinned,
    report: &mut dyn FnMut(f64),
) -> Result<(), InstallError> {
    report(0.0);
    // Installed means the pinned bytes in a folder that holds nothing else, which is what a load
    // needs. A folder with a stray file and the right runtime in it only loses the stray (a
    // `.DS_Store` must not cost the download of the wheel again); anything else installs again from
    // a clean folder.
    let mut installed = held_with(models, runtime);
    if installed.as_ref().err() == Some(&LoadError::Stray) && remove_strays(models, runtime).is_ok()
    {
        installed = held_with(models, runtime);
    }
    if installed.is_err() {
        let wheel = download(
            fetch,
            &runtime.wheel.url,
            runtime.wheel.size,
            &runtime.wheel.sha256,
        )?;
        // Every file is checked before any is written, and the library is written last: its
        // presence is what says the runtime is installed, so a crash in between leaves a runtime
        // that installs again, never one with no license and notices.
        let mut files = Vec::new();
        for entry in runtime
            .notices
            .iter()
            .chain(std::iter::once(&runtime.library))
        {
            let bytes = entry_of(&wheel, entry)?;
            if !is_pinned(&bytes, entry.size, &entry.sha256) {
                return Err(InstallError::Mismatch);
            }
            files.push((entry, bytes));
        }
        let folder = folder(models);
        remove(models).map_err(|_| InstallError::Write)?;
        ensure_private_dir(&folder).map_err(|_| InstallError::Write)?;
        for (entry, bytes) in files {
            write_atomic(
                &folder.join(&entry.name),
                &bytes,
                WriteMode::KeepPermissions,
            )
            .map_err(|_| InstallError::Write)?;
        }
    }
    report(1.0);
    Ok(())
}

/// Takes the runtime off the disk; what is not there is no error.
pub fn remove(models: &Path) -> std::io::Result<()> {
    match std::fs::remove_dir_all(folder(models)) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pins::{Entry, Pin};
    use std::{cell::RefCell, io::Write as _, path::PathBuf};

    /// "abc", whose SHA-256 is the one every test of a hash starts from.
    const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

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
        soyeht_platform::testing::scratch_dir(&format!("onnx-runtime-{name}"))
    }

    /// The names in the runtime's folder, in order.
    fn names_in(models: &std::path::Path) -> Vec<String> {
        let mut names: Vec<_> = std::fs::read_dir(folder(models))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn entry(path: &str, name: &str) -> Entry {
        Entry {
            path: path.into(),
            name: name.into(),
            size: 3,
            sha256: ABC.into(),
        }
    }

    /// A wheel with the three files of a runtime, and what would pin it.
    fn wheel() -> (Vec<u8>, Pinned) {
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
        let runtime = Pinned {
            wheel: Pin {
                url: "https://example.test/w.whl".into(),
                size: bytes.len() as u64,
                sha256: crate::sha256_hex(&bytes),
            },
            library: entry(
                "onnxruntime/capi/libonnxruntime.so.1",
                "libonnxruntime.so.1",
            ),
            notices: vec![
                entry("onnxruntime/LICENSE", "LICENSE"),
                entry("onnxruntime/ThirdPartyNotices.txt", "ThirdPartyNotices.txt"),
            ],
        };
        (bytes, runtime)
    }

    #[test]
    fn the_runtime_is_taken_out_of_its_wheel_with_its_license_and_nothing_else() {
        let (bytes, runtime) = wheel();
        let models = scratch("runtime");
        let server = Server::serving(&bytes);
        let mut shares = Vec::new();
        install_with(&models, &server, &runtime, &mut |share| shares.push(share)).unwrap();
        assert_eq!(shares, [0.0, 1.0]);
        assert_eq!(
            names_in(&models),
            ["LICENSE", "ThirdPartyNotices.txt", "libonnxruntime.so.1"]
        );
        // The limit is the pinned size and one byte: a file that is too long is not held.
        assert_eq!(server.requests.borrow()[0].1, bytes.len() + 1);
        // A second install fetches nothing.
        install_with(&models, &server, &runtime, &mut |_| {}).unwrap();
        assert_eq!(server.requests.borrow().len(), 1);
        // A stray file beside the right runtime costs no download: it is removed.
        std::fs::write(folder(&models).join(".DS_Store"), b"x").unwrap();
        install_with(&models, &server, &runtime, &mut |_| {}).unwrap();
        assert_eq!(server.requests.borrow().len(), 1);
        assert_eq!(
            names_in(&models),
            ["LICENSE", "ThirdPartyNotices.txt", "libonnxruntime.so.1"]
        );
        // A library of the pinned size with other bytes, and a file planted beside it, are not an
        // installed runtime: the next install fetches again and leaves only the pinned files.
        std::fs::write(folder(&models).join("libonnxruntime.so.1"), b"xyz").unwrap();
        std::fs::write(folder(&models).join("libstdc++.so.6"), b"planted").unwrap();
        install_with(&models, &server, &runtime, &mut |_| {}).unwrap();
        assert_eq!(server.requests.borrow().len(), 2);
        assert_eq!(
            names_in(&models),
            ["LICENSE", "ThirdPartyNotices.txt", "libonnxruntime.so.1"]
        );
        remove(&models).unwrap();
        assert!(!folder(&models).exists());
        remove(&models).unwrap();
    }

    #[test]
    fn a_wheel_that_is_not_the_pinned_one_or_misses_an_entry_installs_nothing() {
        let (bytes, mut runtime) = wheel();
        let models = scratch("badwheel");
        let attempt = |served: &[u8], runtime: &Pinned| {
            install_with(&models, &Server::serving(served), runtime, &mut |_| {})
        };
        let mut changed = bytes.clone();
        changed[10] ^= 1;
        assert_eq!(attempt(&changed, &runtime), Err(InstallError::Mismatch));
        runtime.library.path = "onnxruntime/capi/missing.so".into();
        assert_eq!(attempt(&bytes, &runtime), Err(InstallError::Mismatch));
        runtime.library.path = "onnxruntime/capi/libonnxruntime.so.1".into();
        runtime.library.sha256 = "0".repeat(64);
        assert_eq!(attempt(&bytes, &runtime), Err(InstallError::Mismatch));
        // A notice that is wrong keeps the library from being written: all are checked first.
        runtime.library.sha256 = ABC.into();
        runtime.notices[1].sha256 = "0".repeat(64);
        assert_eq!(attempt(&bytes, &runtime), Err(InstallError::Mismatch));
        assert!(!folder(&models).exists());
    }

    #[test]
    fn a_file_that_is_not_the_pinned_one_is_refused_and_a_refusal_of_the_host_is_told() {
        for served in [&b"abd"[..], &b"abcd"[..], &b""[..]] {
            assert_eq!(
                download(&Server::serving(served), "https://example.test/m", 3, ABC),
                Err(InstallError::Mismatch)
            );
        }
        let refused = Server {
            answer: Err(InstallError::Status(404)),
            requests: RefCell::new(Vec::new()),
        };
        assert_eq!(
            download(&refused, "https://example.test/m", 3, ABC),
            Err(InstallError::Status(404))
        );
        assert_eq!(
            download(&Server::serving(b"abc"), "https://example.test/m", 3, ABC),
            Ok(b"abc".to_vec())
        );
    }

    #[test]
    fn a_download_has_the_time_its_size_needs() {
        assert_eq!(download_seconds(0), 120);
        // A decoder of 157 MB gets about ten minutes more than a file of a few kilobytes.
        assert!((700..800).contains(&download_seconds(157_000_000 + 1)));
    }
}
