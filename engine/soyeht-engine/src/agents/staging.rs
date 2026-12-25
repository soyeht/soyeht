//! The folder that holds the bytes sent with prompts, as `<sha256>/<name>`. Two prompts that carry the
//! same file name the same path, so a refused prompt takes away only what no other prompt has.
//!
//! The disk work runs off the Core lock (ADR 0079), one prompt at a time.

use super::attachments::PreparedAttachment;
use crate::{
    errors::{self, Result},
    immutable_file,
};
use soyeht_platform::log;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

#[derive(Clone, Default)]
pub(crate) struct Staging(Arc<Shared>);

#[derive(Default)]
struct Shared {
    /// Held by the disk work, and so never by a holder of the Core lock.
    disk: Mutex<()>,
    /// The files of the prompts that are neither queued nor refused yet. Held for a look, never
    /// across disk work.
    files: Mutex<BTreeMap<PathBuf, Use>>,
}

#[derive(Default)]
struct Use {
    prompts: usize,
    /// One of these prompts put the file there.
    made: bool,
    /// One of them was queued, so the file stays.
    kept: bool,
}

/// The files of one prompt, until it is queued or refused.
pub(super) struct Claim {
    staging: Staging,
    paths: BTreeSet<PathBuf>,
}

/// Neither mutex guards a value that a panic leaves half made.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Staging {
    pub(super) fn claim(&self, files: &[PreparedAttachment]) -> Claim {
        let paths: BTreeSet<_> = files
            .iter()
            .filter_map(PreparedAttachment::sent)
            .map(|(path, _)| path.to_owned())
            .collect();
        let mut uses = lock(&self.0.files);
        for path in &paths {
            uses.entry(path.clone()).or_default().prompts += 1;
        }
        Claim {
            staging: self.clone(),
            paths,
        }
    }

    /// One prompt less names `path`. Whether nobody has the file now, and a prompt put it there.
    fn release(&self, path: &Path) -> bool {
        let mut files = lock(&self.0.files);
        let Some(used) = files.get_mut(path) else {
            return false;
        };
        used.prompts -= 1;
        if used.prompts > 0 {
            return false;
        }
        let unwanted = used.made && !used.kept;
        files.remove(path);
        unwanted
    }

    fn mark(&self, path: &Path, mark: impl FnOnce(&mut Use)) {
        if let Some(used) = lock(&self.0.files).get_mut(path) {
            mark(used);
        }
    }
}

impl Claim {
    /// Writes and flushes the bytes that are not there yet.
    pub(super) fn write(&self, files: &[PreparedAttachment]) -> Result<()> {
        if self.paths.is_empty() {
            return Ok(());
        }
        let _disk = lock(&self.staging.0.disk);
        for (path, bytes) in files.iter().filter_map(PreparedAttachment::sent) {
            if let Err(error) = fs::symlink_metadata(path)
                && error.kind() == io::ErrorKind::NotFound
            {
                self.staging.mark(path, |used| used.made = true);
                make_folder(path)?;
            }
            immutable_file::publish(path, bytes).map_err(errors::io)?;
        }
        Ok(())
    }

    /// The prompt is queued: its files stay.
    pub(super) fn keep(self) {
        for path in &self.paths {
            self.staging.mark(path, |used| used.kept = true);
        }
    }

    /// The prompt is refused: what it alone put there goes.
    pub(super) fn discard(mut self) {
        if self.paths.is_empty() {
            return;
        }
        let _disk = lock(&self.staging.0.disk);
        for path in std::mem::take(&mut self.paths) {
            if self.staging.release(&path)
                && let Err(error) = remove(&path)
            {
                log::failure("engine.attachment_discard_failed", &error);
            }
        }
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        for path in &self.paths {
            self.staging.release(path);
        }
    }
}

/// Makes the folder of `path`, on the disk as the file will be.
fn make_folder(path: &Path) -> io::Result<()> {
    let Some(folder) = path.parent() else {
        return Ok(());
    };
    fs::create_dir_all(folder)?;
    for above in folder.ancestors().skip(1).take(2) {
        soyeht_platform::fs::sync_directory(above)?;
    }
    Ok(())
}

fn remove(path: &Path) -> io::Result<()> {
    let gone = |error: io::Error| match error.kind() {
        // The write that failed never made it, or a file of another name is beside it.
        io::ErrorKind::NotFound | io::ErrorKind::DirectoryNotEmpty => Ok(()),
        _ => Err(error),
    };
    fs::remove_file(path).or_else(gone)?;
    path.parent()
        .map_or(Ok(()), |folder| fs::remove_dir(folder).or_else(gone))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::attachments::tests::sent_file;
    use std::{sync::mpsc, thread, time::Duration};

    /// What a prompt that carries the same file does once another one put it there.
    fn after_the_first_is_refused(second: impl FnOnce(Claim)) -> bool {
        let root = crate::supervisor_link::tests::short_directory();
        let (staging, path) = (Staging::default(), root.join("digest/notes.md"));
        let files = [sent_file(&path, b"notes")];
        let (first, other) = (staging.claim(&files), staging.claim(&files));
        first.write(&files).unwrap();
        first.discard();
        assert!(path.exists(), "the other prompt still names it");
        other.write(&files).unwrap();
        second(other);
        assert!(lock(&staging.0.files).is_empty());
        let there = path.exists();
        fs::remove_dir_all(root).unwrap();
        there
    }

    #[test]
    fn a_file_two_prompts_carry_goes_only_when_both_are_refused() {
        assert!(after_the_first_is_refused(Claim::keep));
        assert!(!after_the_first_is_refused(Claim::discard));
    }

    #[test]
    fn a_prompt_with_no_sent_bytes_does_not_wait_for_the_disk_work_of_another() {
        let staging = Staging::default();
        let (written, refused) = (staging.claim(&[]), staging.claim(&[]));
        let another = lock(&staging.0.disk);
        let (sender, ended) = mpsc::channel();
        let prompts = thread::spawn(move || {
            written.write(&[]).unwrap();
            refused.discard();
            sender.send(()).unwrap();
        });
        // Bounded, so that a prompt that waits fails this test and does not hang it.
        let went_on = ended.recv_timeout(Duration::from_secs(10));
        drop(another);
        prompts.join().unwrap();
        assert!(went_on.is_ok());
    }

    #[test]
    fn a_refused_prompt_leaves_the_file_an_earlier_one_or_one_beside_it_was_queued_with() {
        let root = crate::supervisor_link::tests::short_directory();
        let (staging, path) = (Staging::default(), root.join("digest/notes.md"));
        let files = [sent_file(&path, b"notes")];
        let (first, beside) = (staging.claim(&files), staging.claim(&files));
        first.write(&files).unwrap();
        first.keep();
        beside.write(&files).unwrap();
        beside.discard();
        assert!(path.exists());
        let later = staging.claim(&files);
        later.write(&files).unwrap();
        later.discard();
        assert!(path.exists());
        fs::remove_dir_all(root).unwrap();
    }
}
