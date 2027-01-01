//! The packages of the avatars this window keeps (ADR 0166 slice 12, contract 19 section 8). The
//! engine builds a package and keeps it; the window brings it here once, and again when the engine
//! has a newer one, into `<data>/avatar-faces/<avatarId>/`, which is where the avatar panes read a
//! face from. The package is read in ranges, each file is checked against the listing the engine
//! gave and the whole against the hash the listing is named by (`soyeht_avatar::check_listing`,
//! the rules the Swift clients pass too), and it is kept only when all of it checks out.

use crate::{Error, Result, rpc::Rpc};
use soyeht_avatar::{DOCUMENT, Entry, check_file, check_listing};
use soyeht_protocol::{
    Avatar, AvatarPackageReadParams, AvatarPackageReadResult, ErrorKind, Request, limits,
};
use std::{
    collections::{BTreeMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
};

/// The folder of the packages of the avatars, in the profile's data directory: one folder for each
/// avatar, `<avatarId>/avatar.json`.
pub const FACES: &str = "avatar-faces";
/// The package a window draws for an avatar it has none for: a folder of its own that a person
/// puts there to try a face.
pub const FIXTURE: &str = "fixture";
/// The hash of the package kept, written beside its files. It is no picture, so no package has a
/// file of that name.
const HASH_FILE: &str = "package.sha256";
/// The folder an install is written to before it is put in place.
const INCOMING: &str = ".incoming-";
const OUTGOING: &str = ".outgoing-";

/// What `Packages::fetch` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kept {
    /// The package is new on this device: the panes that draw the avatar read it again.
    Newly,
    /// The device had it already: nothing changed.
    Already,
}

/// One package is fetched at a time, whichever avatar it is for: the engine's queue holds a few
/// requests' answers, not a flood of them.
static FETCH: Mutex<()> = Mutex::new(());
/// An install, a removal and a prune take turns, so a folder is never removed while it is being
/// written. None of them waits for a download. Each folder's counter advances on `forget` or
/// `prune` so a download that began before it does not install over the removal.
static TURN: Mutex<BTreeMap<PathBuf, u64>> = Mutex::new(BTreeMap::new());

fn in_turn() -> MutexGuard<'static, BTreeMap<PathBuf, u64>> {
    TURN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One range of a package file, as `avatar.package.read` answers it.
pub struct Chunk {
    /// The size of the whole file.
    pub size: u64,
    pub data: Vec<u8>,
}

/// How the bytes of a package come from the engine. A connection is one; a test passes its own.
pub trait PackageReader {
    fn read(
        &self,
        avatar_id: &str,
        package_hash: &str,
        path: &str,
        offset: u64,
        length: usize,
    ) -> Result<Chunk>;
}

impl PackageReader for Rpc {
    fn read(
        &self,
        avatar_id: &str,
        package_hash: &str,
        path: &str,
        offset: u64,
        length: usize,
    ) -> Result<Chunk> {
        let request = Request::AvatarPackageRead(AvatarPackageReadParams {
            avatar_id: avatar_id.to_owned(),
            package_hash: package_hash.to_owned(),
            path: path.to_owned(),
            offset: offset.to_string(),
            length: length.to_string(),
        });
        let (result, data) = self.call_download(&request).map_err(|error| match error {
            // The engine has another package now: this one is gone and nothing was kept.
            Error::Remote(refusal) if refusal.data.kind == ErrorKind::StaleVersion => {
                Error::Invalid("package_superseded")
            }
            other => other,
        })?;
        let answer = serde_json::from_value::<AvatarPackageReadResult>(result)?;
        let same = answer.avatar_id == avatar_id
            && answer.package_hash == package_hash
            && answer.path == path
            && answer.offset == offset.to_string();
        let size = answer.size.parse::<u64>();
        match size {
            Ok(size) if same => Ok(Chunk { size, data }),
            _ => Err(Error::Invalid("package_read_not_the_one_asked")),
        }
    }
}

/// A name that can be the folder of an avatar's package: letters, digits, `_` and `-`.
fn is_folder_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name != FIXTURE
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

/// The packages kept in one folder.
pub struct Packages {
    root: PathBuf,
}

impl Packages {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    /// The packages of the profile's data directory.
    pub fn of_profile() -> Result<Self> {
        Ok(Self::new(
            crate::profile::data_directory_of_profile()?.join(FACES),
        ))
    }

    fn folder(&self, avatar_id: &str) -> Result<PathBuf> {
        if is_folder_name(avatar_id) {
            Ok(self.root.join(avatar_id))
        } else {
            Err(Error::Invalid("avatar_id_not_a_folder_name"))
        }
    }

    /// The hash of the package kept for `avatar_id`, when one is.
    pub fn kept_hash(&self, avatar_id: &str) -> Option<String> {
        let Ok(folder) = self.folder(avatar_id) else {
            return None;
        };
        // No hash file is what a package that was never kept looks like.
        match fs::read_to_string(folder.join(HASH_FILE)) {
            Ok(text) if text.trim().len() == 64 && folder.join(DOCUMENT).is_file() => {
                Some(text.trim().to_owned())
            }
            _ => None,
        }
    }

    /// Brings the package `avatar` has ready to this device, unless it is kept already.
    pub fn fetch(&self, avatar: &Avatar, reader: &dyn PackageReader) -> Result<Kept> {
        let build = avatar
            .build
            .as_ref()
            .filter(|build| build.state == "ready")
            .ok_or(Error::Invalid("avatar_has_no_package"))?;
        let (Some(hash), Some(listed)) = (build.package_hash.as_deref(), build.files.as_ref())
        else {
            return Err(Error::Invalid("avatar_has_no_package"));
        };
        let folder = self.folder(&avatar.avatar_id)?;
        let entries = listed
            .iter()
            .map(|file| Entry::from_wire(&file.path, &file.bytes, &file.sha256))
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|error| Error::Invalid(error.kind()))?;
        check_listing(hash, &entries).map_err(|error| Error::Invalid(error.kind()))?;
        self.fetch_checked(&avatar.avatar_id, &folder, hash, &entries, reader)
    }

    fn fetch_checked(
        &self,
        avatar_id: &str,
        folder: &Path,
        hash: &str,
        entries: &[Entry],
        reader: &dyn PackageReader,
    ) -> Result<Kept> {
        let _fetch = FETCH.lock().unwrap_or_else(PoisonError::into_inner);
        let epoch = {
            let mut turns = in_turn();
            if self.kept_hash(avatar_id).as_deref() == Some(hash) && files_present(folder, entries)
            {
                return Ok(Kept::Already);
            }
            *turns.entry(folder.to_path_buf()).or_insert(0)
        };
        let mut files = Vec::with_capacity(entries.len());
        for entry in entries {
            let data = read_file(reader, avatar_id, hash, entry)?;
            check_file(entry, &data).map_err(|error| Error::Invalid(error.kind()))?;
            files.push((entry.path.as_str(), data));
        }
        let turns = in_turn();
        if turns.get(folder).copied() != Some(epoch) {
            return Err(Error::Invalid("package_superseded"));
        }
        self.install(avatar_id, hash, &files)?;
        Ok(Kept::Newly)
    }

    /// Writes the files to a folder of their own and puts it in place of the package kept, so a
    /// pane that loads the folder finds the package before or the package after.
    fn install(&self, avatar_id: &str, hash: &str, files: &[(&str, Vec<u8>)]) -> Result<()> {
        let target = self.folder(avatar_id)?;
        fs::create_dir_all(&self.root)?;
        let staging = self
            .root
            .join(format!("{INCOMING}{}", uuid::Uuid::new_v4()));
        let written = write_files(&staging, hash, files).and_then(|()| swap(&staging, &target));
        if written.is_err() {
            remove_folder(&staging);
        }
        Ok(written?)
    }

    /// Removes the package kept for `avatar_id`.
    pub fn forget(&self, avatar_id: &str) {
        let mut turns = in_turn();
        if let Ok(folder) = self.folder(avatar_id) {
            let epoch = turns.entry(folder.clone()).or_insert(0);
            *epoch = epoch.wrapping_add(1);
            remove_folder(&folder);
        }
    }

    /// Removes the packages of the avatars that are not in `library`, and what an install that did
    /// not finish left. The fixture is the person's own and stays.
    pub fn prune(&self, library: &HashSet<String>) {
        let mut turns = in_turn();
        for (folder, epoch) in turns.iter_mut() {
            if folder.parent() == Some(self.root.as_path())
                && folder
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| is_folder_name(name) && !library.contains(name))
            {
                *epoch = epoch.wrapping_add(1);
            }
        }
        let names = match fs::read_dir(&self.root) {
            Ok(names) => names,
            // No folder, so nothing is kept.
            Err(error) if error.kind() == io::ErrorKind::NotFound => return,
            Err(error) => {
                soyeht_platform::log::failure("desktop.avatar_packages_not_listed", &error);
                return;
            }
        };
        for entry in names.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let leftover = name.starts_with(INCOMING) || name.starts_with(OUTGOING);
            if leftover || (is_folder_name(&name) && !library.contains(&name)) {
                remove_folder(&entry.path());
            }
        }
    }
}

/// True when every listed file exists in `folder` as a regular file with its listed byte size.
fn files_present(folder: &Path, entries: &[Entry]) -> bool {
    entries.iter().all(|entry| {
        let mut path = folder.to_path_buf();
        path.extend(entry.path.split('/'));
        fs::metadata(path).is_ok_and(|meta| meta.is_file() && meta.len() == entry.bytes)
    })
}

/// Every range of one file, read in order and joined. The longest range the engine sends is
/// `attachmentPayloadBytes`.
fn read_file(
    reader: &dyn PackageReader,
    avatar_id: &str,
    hash: &str,
    entry: &Entry,
) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    while (data.len() as u64) < entry.bytes {
        let want = usize::try_from(entry.bytes - data.len() as u64)
            .map_or(limits::ATTACHMENT_PAYLOAD_BYTES, |left| {
                left.min(limits::ATTACHMENT_PAYLOAD_BYTES)
            });
        let chunk = reader.read(avatar_id, hash, &entry.path, data.len() as u64, want)?;
        if chunk.size != entry.bytes || chunk.data.is_empty() || chunk.data.len() > want {
            return Err(Error::Invalid("package_read_not_the_one_asked"));
        }
        data.extend_from_slice(&chunk.data);
    }
    Ok(data)
}

fn write_files(folder: &Path, hash: &str, files: &[(&str, Vec<u8>)]) -> io::Result<()> {
    fs::create_dir(folder)?;
    for (path, data) in files {
        let mut at = folder.to_path_buf();
        let names: Vec<&str> = path.split('/').collect();
        // One level at a time and never above `folder`: a staging folder that is gone is an error
        // and is not made again.
        for name in &names[..names.len() - 1] {
            at.push(name);
            match fs::create_dir(&at) {
                Err(error) if error.kind() != io::ErrorKind::AlreadyExists => return Err(error),
                _ => {}
            }
        }
        fs::write(at.join(names[names.len() - 1]), data)?;
    }
    fs::write(folder.join(HASH_FILE), hash)
}

/// Puts `staging` where `target` is: the one that is there goes aside first, since a folder cannot
/// be renamed over a folder that has files in it. For the time between the two renames there is no
/// folder, so a pane that loads then finds no face; it reads again when the package is reported
/// kept, which is after the second rename.
fn swap(staging: &Path, target: &Path) -> io::Result<()> {
    let aside = target.with_file_name(format!(
        "{OUTGOING}{}",
        target
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
    ));
    let had = target.exists();
    if had {
        remove_folder(&aside);
        fs::rename(target, &aside)?;
    }
    if let Err(error) = fs::rename(staging, target) {
        if had {
            // The package that was kept stays kept.
            fs::rename(&aside, target)?;
        }
        return Err(error);
    }
    if had {
        remove_folder(&aside);
    }
    Ok(())
}

/// A folder that cannot be removed is a folder the next prune removes: no caller can do more.
fn remove_folder(folder: &Path) {
    if let Err(error) = fs::remove_dir_all(folder)
        && error.kind() != io::ErrorKind::NotFound
    {
        soyeht_platform::log::failure("desktop.avatar_package_not_removed", &error);
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod concurrency_tests {
    use super::*;
    use sha2::{Digest, Sha256};
    use std::{sync::mpsc, time::Duration};

    struct BlockingReader {
        entered: mpsc::Sender<()>,
        release: Mutex<mpsc::Receiver<()>>,
        data: Vec<u8>,
    }

    impl PackageReader for BlockingReader {
        fn read(
            &self,
            _avatar_id: &str,
            _package_hash: &str,
            _path: &str,
            _offset: u64,
            _length: usize,
        ) -> Result<Chunk> {
            // ignored: the test may already have moved on.
            let _ = self.entered.send(());
            // ignored: unblocks when the test releases or drops the sender.
            let _ = self
                .release
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .recv();
            Ok(Chunk {
                size: self.data.len() as u64,
                data: self.data.clone(),
            })
        }
    }

    fn fetch_while_paused(
        packages: &Packages,
        avatar_id: &str,
        during_download: impl FnOnce() + Send,
    ) -> (Result<Kept>, String) {
        let data = b"{\"version\":1}".to_vec();
        let hash: String = Sha256::digest(&data)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let entry = Entry::from_wire(DOCUMENT, &data.len().to_string(), &hash).unwrap();
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let reader = BlockingReader {
            entered: entered_tx,
            release: Mutex::new(release_rx),
            data,
        };
        let folder = packages.folder(avatar_id).unwrap();
        let fetched = std::thread::scope(|scope| {
            let fetch = scope
                .spawn(|| packages.fetch_checked(avatar_id, &folder, &hash, &[entry], &reader));
            entered_rx.recv_timeout(Duration::from_secs(30)).unwrap();
            during_download();
            // ignored: the reader may already have finished.
            let _ = release_tx.send(());
            fetch.join().unwrap()
        });
        (fetched, hash)
    }

    #[test]
    fn a_slow_download_does_not_block_forgetting_another_avatar() {
        let root = std::env::temp_dir().join(format!("soyeht-turn-{}", uuid::Uuid::new_v4()));
        let other = root.join("other");
        fs::create_dir_all(&other).unwrap();
        fs::write(other.join(DOCUMENT), b"{}").unwrap();
        let packages = Packages::new(root.clone());
        let mut forgot_in_time = false;
        let (fetched, hash) = fetch_while_paused(&packages, "slow", || {
            let (done_tx, done_rx) = mpsc::channel();
            std::thread::scope(|scope| {
                let forget = scope.spawn(|| {
                    packages.forget("other");
                    // ignored: the receiver may have timed out.
                    let _ = done_tx.send(());
                });
                forgot_in_time = done_rx.recv_timeout(Duration::from_secs(30)).is_ok();
                forget.join().unwrap();
            });
        });
        let kept = packages.kept_hash("slow");
        let other_exists = other.exists();
        remove_folder(&root);
        assert!(
            forgot_in_time,
            "forget blocked while another avatar was downloading"
        );
        assert!(!other_exists);
        assert_eq!(fetched.unwrap(), Kept::Newly);
        assert_eq!(kept.as_deref(), Some(hash.as_str()));
    }

    #[test]
    fn forgetting_or_pruning_during_a_download_skips_install() {
        let root = std::env::temp_dir().join(format!("soyeht-race-{}", uuid::Uuid::new_v4()));
        let packages = Packages::new(root.clone());
        let (forgotten, _) = fetch_while_paused(&packages, "a1", || packages.forget("a1"));
        assert!(matches!(
            forgotten,
            Err(Error::Invalid("package_superseded"))
        ));
        assert_eq!(packages.kept_hash("a1"), None);
        assert!(!root.join("a1").exists());

        let (pruned, _) = fetch_while_paused(&packages, "a1", || packages.prune(&HashSet::new()));
        assert!(matches!(pruned, Err(Error::Invalid("package_superseded"))));
        assert_eq!(packages.kept_hash("a1"), None);
        assert!(!root.join("a1").exists());

        let (kept, hash) = fetch_while_paused(&packages, "a1", || {});
        assert_eq!(kept.unwrap(), Kept::Newly);
        assert_eq!(packages.kept_hash("a1").as_deref(), Some(hash.as_str()));
        remove_folder(&root);
    }
}
