//! Opening a pane's log. A file that cannot be read in full never costs more than what cannot be
//! read (contract 07, section 5): its whole records before the damage are restored, the files after it
//! too, with a declared gap between, and the file itself is set aside in the pane's folder, never
//! deleted and never written to. The records go on in a clean copy.

use super::{
    Entry, Log, MAGIC, Record, Segment, SharedRecord, Unsynced,
    append::{GAP_SIZE, encode, put},
    filename, flush_directory, flush_to_disk, read_record,
    sizes::Sizes,
};
use crate::{Error, Result};
use soyeht_platform::{
    fs::{OpenOptionsPrivateExt, set_private_dir},
    log::Failure,
};
use soyeht_protocol::limits;
use std::{
    collections::{BTreeSet, VecDeque},
    fs::{self, OpenOptions},
    io::{self, ErrorKind, Read, Seek},
    path::{Path, PathBuf},
};

/// What the name of a file set aside has after the name it had, with its turn after it.
const SET_ASIDE: &str = ".damaged-";

/// What the name of the clean copy of a file has after the name of the file, until it takes its place.
const CLEAN: &str = ".clean";

/// The files set aside that a pane keeps: one more replaces the oldest.
pub const KEPT_SET_ASIDE: usize = 4;

/// What opening a log found wrong. Kinds only, never a message or a path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Damage {
    /// The first thing that was wrong.
    pub kind: String,
    /// The files that could not be read in full.
    pub files: usize,
    /// Why the files were not put right and take no write (see [`Log::is_writable`]).
    pub refusal: Option<String>,
}

/// One segment file as it was read.
struct Found {
    number: u64,
    entries: Vec<Entry>,
    /// Where the whole records end; zero in a file with no header.
    size: u64,
    /// The output that is lost after its records, when a later file goes on past it.
    gap: Option<(u64, u64)>,
    /// It ends in a write that never ended.
    torn: bool,
    damage: Option<Error>,
}

impl Found {
    fn read(directory: &Path, number: u64) -> Self {
        let mut found = Self {
            number,
            entries: Vec::new(),
            size: 0,
            gap: None,
            torn: false,
            damage: None,
        };
        found.damage = found.read_records(&directory.join(filename(number))).err();
        found
    }

    fn read_records(&mut self, path: &Path) -> Result<()> {
        // A named pipe would hold back who opens it.
        if !fs::symlink_metadata(path)?.is_file() {
            return Err(Error::InvalidSegmentEntry);
        }
        let mut options = OpenOptions::new();
        options.read(true);
        let writable = options.clone().write(true).open_no_follow(path);
        let (mut file, writable) = match writable {
            Ok(file) => (file, Ok(())),
            Err(error) => (options.open_no_follow(path)?, Err(error.into())),
        };
        let length = file.metadata()?.len();
        let mut magic = [0; MAGIC.len()];
        file.read_exact(&mut magic)?;
        if &magic != MAGIC {
            return Err(Error::InvalidSegmentHeader);
        }
        self.size = MAGIC.len() as u64;
        #[cfg(feature = "test-support")]
        super::busy_disk::read(self.number)?;
        while self.size < length {
            let record = read_record(&mut file)?;
            let end = file.stream_position()?;
            // A clean copy holds one gap more than what was written to its file.
            if end > limits::SEGMENT_BYTES as u64 + GAP_SIZE {
                return Err(Error::InvalidSegmentHeader);
            }
            if self.end().is_some_and(|end| end != record.from()) {
                return Err(Error::SegmentHole);
            }
            self.entries.push(Entry {
                file: self.number,
                position: self.size,
                from: record.from(),
                end: record.end(),
                gap: matches!(record, Record::Gap { .. }),
            });
            self.size = end;
        }
        // What can be read is restored, and a file that takes no write is not written to.
        writable
    }

    fn from(&self) -> Option<u64> {
        self.entries.first().map(|entry| entry.from)
    }

    fn end(&self) -> Option<u64> {
        self.entries.last().map(|entry| entry.end)
    }

    /// The newest file ends where the engine ended: a record cut short there was never flushed, so
    /// it was not acknowledged, and is not damage.
    fn allow_torn_tail(&mut self) {
        self.torn = self.damage.take_if(|damage| {
            matches!(damage, Error::Io(error) if error.kind() == ErrorKind::UnexpectedEof)
        }).is_some();
    }

    /// Takes nothing of the file.
    fn refuse(&mut self, damage: Error) {
        self.entries.clear();
        self.size = MAGIC.len() as u64;
        self.damage = Some(damage);
    }

    /// Declares the output from `from` to `to` lost: this file ended there, and the next one goes on
    /// from `to`. A gap it already ended with becomes part of this one, so a clean copy never holds
    /// more than one past what was written to its file.
    fn declare_gap(&mut self, from: u64, to: u64) {
        self.size = self.size.max(MAGIC.len() as u64);
        let before = self.entries.pop_if(|last| last.gap);
        let from = before.map_or(from, |gap| {
            self.size = gap.position;
            gap.from
        });
        self.entries.push(Entry {
            file: self.number,
            position: self.size,
            from,
            end: to,
            gap: true,
        });
        self.size += GAP_SIZE;
        self.gap = Some((from, to));
        self.damage.get_or_insert(Error::SegmentHole);
    }

    /// Sets the damaged file aside, with a clean copy of its records in its place.
    fn replace(&self, directory: &Path) -> Result<()> {
        let name = filename(self.number);
        let path = directory.join(&name);
        if self.entries.is_empty() {
            fs::rename(&path, make_room_aside(directory, &name)?)?;
            return Ok(());
        }
        let mut bytes = Vec::new();
        let whole = self.size - self.gap.map_or(0, |_| GAP_SIZE);
        if whole > MAGIC.len() as u64 {
            let file = OpenOptions::new().read(true).open_no_follow(&path)?;
            file.take(whole).read_to_end(&mut bytes)?;
        } else {
            bytes.extend_from_slice(MAGIC);
        }
        if let Some((from, to)) = self.gap {
            encode(&SharedRecord::Gap { from, to }, &mut bytes);
        }
        let copy = directory.join(format!("{name}{CLEAN}"));
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(true).owner_only();
        let mut file = options.open_no_follow(&copy)?;
        put(&mut file, &bytes)?;
        flush_to_disk(&file, &copy)?;
        drop(file);
        // With a second name for the damaged file its place is never empty, whenever the engine
        // ends. What takes no second name (a folder, some file systems) is moved, and an engine that
        // ends before the copy is in the place leaves that to the next one (`settle_copies`).
        let aside = make_room_aside(directory, &name)?;
        fs::hard_link(&path, &aside).or_else(|_| {
            flush_directory(directory)?;
            fs::rename(&path, &aside)
        })?;
        fs::rename(&copy, &path)?;
        Ok(())
    }

    /// Takes the end off that was never written in full.
    fn cut_torn_tail(&self, directory: &Path) -> io::Result<()> {
        let path = directory.join(filename(self.number));
        if self.size == 0 {
            return fs::remove_file(&path);
        }
        let file = OpenOptions::new().write(true).open_no_follow(&path)?;
        file.set_len(self.size)?;
        flush_to_disk(&file, &path)
    }
}

impl Log {
    /// Opens the log of `directory` with all that can be read of it. Damaged files never fail this:
    /// see [`Log::damage`]. It fails when the folder can neither be used nor made.
    pub fn open(directory: &Path) -> Result<Self> {
        let mut log = Self::unwritable(directory);
        let (mut numbers, moved) = segment_numbers(directory)?;
        let copies = settle_copies(directory);
        if matches!(copies, Ok(true)) {
            numbers = list_segments(directory)?;
        }
        let mut found: Vec<Found> = numbers
            .into_iter()
            .map(|number| Found::read(directory, number))
            .collect();
        if let Some(newest) = found.last_mut() {
            newest.allow_torn_tail();
            log.recovered_truncated_tail = newest.torn;
        }
        // Not a damage: the file may be read whole at the next start, so none is touched now.
        let refusal = found
            .iter()
            .filter_map(|file| file.damage.as_ref())
            .find(|error| !is_damage(error))
            .map(kind);
        let mut end = None;
        for index in 0..found.len() {
            if let Some((from, end)) = found[index].from().zip(end) {
                if from > end {
                    found[index - 1].declare_gap(end, from);
                } else if from < end {
                    // It tells again, or otherwise, what the files before it told.
                    found[index].refuse(Error::InvalidTerminalRecord);
                }
            }
            end = found[index].end().or(end);
        }
        log.next = end.unwrap_or(0);
        log.sizes = Sizes::open(directory, log.next);
        let damaged = found.iter().filter(|file| file.damage.is_some());
        let mut kinds = moved
            .iter()
            .chain(damaged.filter_map(|file| file.damage.as_ref()));
        if let Some(first) = kinds.next() {
            log.damage = Some(Damage {
                kind: kind(first),
                files: 1 + kinds.count(),
                refusal: None,
            });
        }
        for file in &found {
            let kept = if file.damage.is_some() {
                !file.entries.is_empty()
            } else {
                file.size > 0
            };
            if kept {
                log.segments.push_back(Segment {
                    number: file.number,
                    size: file.size,
                });
            }
        }
        let settled = match refusal {
            Some(refusal) => Err(refusal),
            None => copies
                .map_err(Error::from)
                .and_then(|changed| log.settle_files(&found, changed))
                .map_err(|error| kind(&error)),
        };
        match settled {
            Ok(()) => log.writable = true,
            // It is read as it is, and the next start tries again.
            Err(refusal) => {
                log.unsynced.clear();
                let damage = log.damage.get_or_insert_with(|| Damage {
                    kind: refusal.clone(),
                    files: 0,
                    refusal: None,
                });
                damage.refusal = Some(refusal);
            }
        }
        log.index = found.into_iter().flat_map(|file| file.entries).collect();
        log.keeps_set_aside =
            !set_aside(directory)?.is_empty() || !clean_copies(directory)?.is_empty();
        Ok(log)
    }

    /// The log of a folder that cannot be used: it holds nothing and takes nothing.
    pub fn unwritable(directory: &Path) -> Self {
        Self {
            directory: directory.into(),
            segments: VecDeque::new(),
            index: VecDeque::new(),
            next: 0,
            unsynced: BTreeSet::new(),
            directory_unsynced: false,
            expired: Vec::new(),
            attempted: 0,
            sizes: Sizes::default(),
            recovered_truncated_tail: false,
            damage: None,
            writable: false,
            keeps_set_aside: false,
        }
    }

    /// Whether the files take what is written. They do not when what is damaged in them could not
    /// be set aside, or when one of them could not be read for now: a write would then go on from
    /// the wrong place.
    pub fn is_writable(&self) -> bool {
        self.writable
    }

    /// Whether the pane's folder has files set aside, for [`remove_set_aside`].
    pub fn keeps_set_aside(&self) -> bool {
        self.keeps_set_aside
    }

    /// Makes the files what the log says they are: what is damaged goes aside, and the end that was
    /// never written in full is cut.
    ///
    /// A record read at start may have been written and never flushed, if the engine ended before
    /// its flush. A log written only by flushed appends can hold such a record only in its newest
    /// file, which is flushed now, before anything is acknowledged: that is one flush per pane,
    /// not one per retained file. The older files stay owed: a log written off the lock (the
    /// terminal, by `prepare` and `commit`) can hold one in any of them, and `take_unsynced`
    /// flushes them before the pane's output is acknowledged.
    fn settle_files(&mut self, found: &[Found], mut changed: bool) -> Result<()> {
        for file in found {
            if file.damage.is_some() {
                file.replace(&self.directory)?;
                changed = true;
            } else if file.torn {
                file.cut_torn_tail(&self.directory)?;
                changed |= file.size == 0;
            } else {
                self.unsynced.insert(file.number);
            }
        }
        if changed {
            flush_directory(&self.directory)?;
        }
        if let Some(newest) = self.segments.back().map(|segment| segment.number)
            && self.unsynced.remove(&newest)
        {
            Unsynced {
                files: vec![(newest, self.directory.join(filename(newest)))],
                directory: None,
            }
            .flush()?;
        }
        Ok(())
    }
}

/// Whether `error` says what a file holds or is. Any other failure of the disk may pass, and a file is
/// not set aside for good because of it.
fn is_damage(error: &Error) -> bool {
    match error {
        Error::Io(error) => matches!(
            error.kind(),
            ErrorKind::UnexpectedEof | ErrorKind::PermissionDenied
        ),
        _ => true,
    }
}

fn kind(error: &Error) -> String {
    match error {
        Error::Io(error) => error.failure_kind(),
        other => format!("{other:?}"),
    }
}

/// The numbers of the segment files of `directory`, in order, and what was wrong with the folder
/// itself. Files with any other name are not the log's and are left alone.
fn segment_numbers(directory: &Path) -> Result<(Vec<u64>, Option<Error>)> {
    let refused = match list_segments(directory) {
        Ok(numbers) => return Ok((numbers, None)),
        Err(error) => error,
    };
    match refused.kind() {
        // The folder is the engine's own, and only for its owner.
        ErrorKind::PermissionDenied => set_private_dir(directory)?,
        ErrorKind::AlreadyExists | ErrorKind::NotADirectory => {
            let name = directory.file_name().unwrap_or_default().to_string_lossy();
            let beside = directory.with_file_name(format!("{name}{SET_ASIDE}0"));
            fs::rename(directory, &beside)?;
            fs::create_dir_all(directory)?;
            fs::rename(&beside, make_room_aside(directory, "history")?)?;
            return Ok((Vec::new(), Some(refused.into())));
        }
        _ => return Err(refused.into()),
    }
    Ok((list_segments(directory)?, None))
}

fn list_segments(directory: &Path) -> io::Result<Vec<u64>> {
    fs::create_dir_all(directory)?;
    let mut numbers = Vec::new();
    for entry in fs::read_dir(directory)? {
        numbers.extend(segment_number(&entry?.file_name().to_string_lossy()));
    }
    numbers.sort_unstable();
    Ok(numbers)
}

/// The number of the segment file `name`, when it is the name of one.
fn segment_number(name: &str) -> Option<u64> {
    let number = u64::from_str_radix(name.strip_suffix(".pty")?, 16).ok()?;
    (filename(number) == name).then_some(number)
}

/// The names of the segment files that have a clean copy which did not take their place.
fn clean_copies(directory: &Path) -> io::Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(directory)? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        let of = name.strip_suffix(CLEAN);
        names.extend(
            of.filter(|of| segment_number(of).is_some())
                .map(str::to_owned),
        );
    }
    Ok(names)
}

/// Ends what an engine left half done: a copy whose file is gone was whole and flushed before the file
/// moved, and takes its place; a copy whose file is there may be a part of one, and goes. Says
/// whether it changed the folder.
fn settle_copies(directory: &Path) -> io::Result<bool> {
    let copies = clean_copies(directory)?;
    for name in &copies {
        let (place, copy) = (
            directory.join(name),
            directory.join(format!("{name}{CLEAN}")),
        );
        match fs::symlink_metadata(&place) {
            Ok(_) => remove(&copy)?,
            Err(error) if error.kind() == ErrorKind::NotFound => fs::rename(&copy, &place)?,
            Err(error) => return Err(error),
        }
    }
    Ok(!copies.is_empty())
}

/// The files set aside in `directory`, the oldest first, each with its turn.
fn set_aside(directory: &Path) -> io::Result<Vec<(u64, PathBuf)>> {
    let mut found: Vec<(u64, PathBuf)> = Vec::new();
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let turn = name
            .rsplit_once(SET_ASIDE)
            .and_then(|(_, turn)| turn.parse().ok());
        found.extend(turn.map(|turn| (turn, entry.path())));
    }
    found.sort_unstable();
    Ok(found)
}

/// Where `name` is to be set aside, once the oldest that leave no room for it are removed.
fn make_room_aside(directory: &Path, name: &str) -> io::Result<PathBuf> {
    let kept = set_aside(directory)?;
    for (_, path) in kept.iter().rev().skip(KEPT_SET_ASIDE - 1) {
        remove(path)?;
    }
    let turn = kept.last().map_or(1, |(last, _)| last.saturating_add(1));
    Ok(directory.join(format!("{name}{SET_ASIDE}{turn}")))
}

/// Removes all that was set aside in the folder of a pane, which is gone, and the copies that were not
/// finished. The caller holds no lock.
pub fn remove_set_aside(directory: &Path) -> io::Result<()> {
    settle_copies(directory)?;
    for (_, path) in set_aside(directory)? {
        remove(&path)?;
    }
    Ok(())
}

/// Removes what was set aside, a folder with all in it.
fn remove(path: &Path) -> io::Result<()> {
    if fs::symlink_metadata(path)?.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}
