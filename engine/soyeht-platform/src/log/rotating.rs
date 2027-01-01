//! A log file with a size bound.
//!
//! At most `keep + 1` files of about `max_bytes` each, rotated only between lines so every
//! record stays a whole JSON line, and any single line cut at [`LINE_MAX_BYTES`]. The engine
//! copies its standard error into one (ADR 0082) and a program with no terminal writes its log
//! lines to one ([`super::to_file`]).

use crate::fs::{OpenOptionsPrivateExt, replace};
use std::{
    borrow::Cow,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
};

/// Size at which a log file rotates.
pub const MAX_BYTES: u64 = 16 * 1024 * 1024;
/// Rotated files kept next to the live one (`engine.log.1` to `engine.log.4`).
pub const KEEP_ROTATED: usize = 4;
/// A single log line is cut here, so one record cannot defeat the size bound.
pub const LINE_MAX_BYTES: usize = 64 * 1024;

pub struct RotatingFile {
    path: PathBuf,
    max_bytes: u64,
    keep: usize,
    file: File,
    written: u64,
}

impl RotatingFile {
    /// Opens `path` for appending. A file that is already over `max_bytes`
    /// rotates first, so a log that grew before this existed stops growing.
    pub fn open(path: &Path, max_bytes: u64, keep: usize) -> io::Result<Self> {
        let file = append(path)?;
        let written = file.metadata()?.len();
        let mut log = Self {
            path: path.to_owned(),
            max_bytes,
            keep,
            file,
            written,
        };
        if log.written >= max_bytes {
            log.rotate()?;
        }
        Ok(log)
    }

    /// Writes whole lines, each cut to [`LINE_MAX_BYTES`]. The file rotates before a line
    /// that would pass the cap, never in the middle of one.
    pub fn write_lines(&mut self, lines: &[u8]) -> io::Result<()> {
        let lines = bounded_lines(lines);
        for line in lines.split_inclusive(|byte| *byte == b'\n') {
            let length = u64::try_from(line.len()).unwrap_or(u64::MAX);
            if self.written > 0 && self.written.saturating_add(length) > self.max_bytes {
                self.rotate()?;
            }
            self.file.write_all(line)?;
            self.written = self.written.saturating_add(length);
        }
        Ok(())
    }

    /// Opens the file again after a write or a rotation that failed. A line that was cut in the
    /// middle is ended, so that the next one starts on its own.
    pub(super) fn reopen(&mut self) -> io::Result<()> {
        let mut log = Self::open(&self.path, self.max_bytes, self.keep)?;
        if log.written > self.written {
            log.write_lines(b"\n")?;
        }
        *self = log;
        Ok(())
    }

    /// Moves each rotated file up by one as far as the first free number, so that a rotation that
    /// fails part way, however often it is tried again, pushes no older file out.
    fn rotate(&mut self) -> io::Result<()> {
        if self.keep == 0 {
            self.file.set_len(0)?;
        } else {
            // A rotation that could not open the new file has moved this one already.
            if self.path.exists() {
                let is_free = |index: &usize| fs::symlink_metadata(self.numbered(*index)).is_err();
                let last = (1..self.keep).find(is_free).unwrap_or(self.keep);
                for index in (1..last).rev() {
                    replace(&self.numbered(index), &self.numbered(index + 1))?;
                }
                replace(&self.path, &self.numbered(1))?;
            }
            // The open file is now a rotated one, and takes no line more.
            self.written = u64::MAX;
            self.file = append(&self.path)?;
        }
        self.written = 0;
        Ok(())
    }

    fn numbered(&self, index: usize) -> PathBuf {
        let mut name = self.path.clone().into_os_string();
        name.push(format!(".{index}"));
        PathBuf::from(name)
    }
}

/// Owner-only when this creates the file: a log can name paths.
pub(super) fn append(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .create(true)
        .append(true)
        .owner_only()
        .open(path)
}

/// `lines` with every line cut to `LINE_MAX_BYTES` and ended with a newline.
fn bounded_lines(lines: &[u8]) -> Cow<'_, [u8]> {
    if lines
        .split(|byte| *byte == b'\n')
        .all(|line| line.len() <= LINE_MAX_BYTES)
    {
        return Cow::Borrowed(lines);
    }
    let mut bounded = Vec::with_capacity(lines.len());
    for line in lines.split_inclusive(|byte| *byte == b'\n') {
        if line.len() > LINE_MAX_BYTES {
            bounded.extend_from_slice(&line[..LINE_MAX_BYTES]);
            bounded.push(b'\n');
        } else {
            bounded.extend_from_slice(line);
        }
    }
    Cow::Owned(bounded)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::scratch_dir as scratch;

    /// `count` whole JSON lines, about a hundred bytes each.
    fn records(count: usize) -> Vec<u8> {
        let pad = "x".repeat(80);
        (0..count)
            .map(|index| format!("{{\"event\":\"test\",\"index\":{index},\"pad\":\"{pad}\"}}\n"))
            .collect::<String>()
            .into_bytes()
    }

    #[test]
    fn a_flood_stays_within_the_cap_and_keeps_whole_lines() {
        let directory = scratch("flood");
        let path = directory.join("a.log");
        let mut log = RotatingFile::open(&path, 10_000, 3).unwrap();
        // 20000 records is about 2 MB, two hundred times the cap.
        log.write_lines(&records(20_000)).unwrap();

        let files: Vec<_> = fs::read_dir(&directory)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        assert_eq!(files.len(), 4, "{files:?}");
        for file in &files {
            let size = fs::metadata(file).unwrap().len();
            assert!(size <= 10_000, "{file:?} is {size} bytes");
            let text = fs::read_to_string(file).unwrap();
            for line in text.lines() {
                assert!(line.starts_with("{\"event\":\"test\"") && line.ends_with('}'));
            }
        }
        // The newest records are in the live file.
        let live = fs::read_to_string(&path).unwrap();
        assert!(live.contains("\"index\":19999"));
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_log_that_is_already_over_the_cap_rotates_on_open() {
        let directory = scratch("over");
        let path = directory.join("a.log");
        fs::write(&path, records(500)).unwrap();
        let before = fs::metadata(&path).unwrap().len();
        let mut log = RotatingFile::open(&path, 10_000, 2).unwrap();
        log.write_lines(b"{\"event\":\"after\"}\n").unwrap();

        assert_eq!(
            fs::metadata(directory.join("a.log.1")).unwrap().len(),
            before
        );
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "{\"event\":\"after\"}\n"
        );
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn an_endless_line_is_cut_instead_of_filling_the_disk() {
        let directory = scratch("endless");
        let path = directory.join("a.log");
        let mut log = RotatingFile::open(&path, 1_000_000, 1).unwrap();
        let mut input = vec![b'a'; LINE_MAX_BYTES * 3 + 7];
        input.extend_from_slice(b"\nlast\n");
        log.write_lines(&input).unwrap();

        let text = fs::read_to_string(&path).unwrap();
        let longest = text.lines().map(str::len).max().unwrap();
        assert_eq!(longest, LINE_MAX_BYTES);
        assert_eq!(text.len(), LINE_MAX_BYTES + "\nlast\n".len());
        assert!(text.ends_with("\nlast\n"));
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_line_cut_in_the_middle_is_ended_when_the_file_is_opened_again() {
        let directory = scratch("reopen");
        let path = directory.join("a.log");
        let mut log = RotatingFile::open(&path, 10_000, 1).unwrap();
        log.write_lines(b"first\n").unwrap();
        log.reopen().unwrap();
        log.write_lines(b"second\n").unwrap();
        // What a write leaves when the disk is full after a part of the line.
        append(&path).unwrap().write_all(b"cut").unwrap();
        log.reopen().unwrap();
        log.write_lines(b"third\n").unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "first\nsecond\ncut\nthird\n"
        );
        fs::remove_dir_all(directory).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_log_the_writer_creates_is_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let directory = scratch("private");
        let path = directory.join("a.log");
        drop(RotatingFile::open(&path, 10_000, 1).unwrap());
        let mode = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "{mode:o}");
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_rotation_that_fails_again_and_again_keeps_every_older_file() {
        let directory = scratch("failed-rotation");
        let path = directory.join("a.log");
        let numbered = |index: usize| directory.join(format!("a.log.{index}"));
        fs::write(numbered(1), "newer\n").unwrap();
        fs::write(numbered(2), "older\n").unwrap();
        // No file can take the place of a folder that holds something.
        fs::create_dir_all(numbered(3).join("in the way")).unwrap();
        let mut log = RotatingFile::open(&path, 10, 3).unwrap();
        log.write_lines(b"live\n").unwrap();
        for _ in 0..5 {
            assert!(log.write_lines(b"does not fit\n").is_err());
        }
        let texts = |of: &[usize]| -> Vec<String> {
            let read = |index: &usize| fs::read_to_string(numbered(*index)).unwrap();
            of.iter().map(read).collect()
        };
        assert_eq!(fs::read_to_string(&path).unwrap(), "live\n");
        assert_eq!(texts(&[1, 2]), ["newer\n", "older\n"]);

        fs::remove_dir_all(numbered(3)).unwrap();
        log.write_lines(b"fits again\n").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "fits again\n");
        assert_eq!(texts(&[1, 2, 3]), ["live\n", "newer\n", "older\n"]);
        fs::remove_dir_all(directory).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn a_rotation_retries_when_the_log_file_is_held_for_a_moment() {
        use std::os::windows::fs::OpenOptionsExt as _;
        let directory = scratch("held-rotation");
        let path = directory.join("a.log");
        let mut log = RotatingFile::open(&path, 10, 2).unwrap();
        log.write_lines(b"first\n").unwrap();
        let held = OpenOptions::new()
            .read(true)
            .share_mode(3)
            .open(&path)
            .unwrap();
        let writer = std::thread::spawn(move || log.write_lines(b"second\n"));
        std::thread::sleep(std::time::Duration::from_millis(60));
        drop(held);
        writer.join().unwrap().unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "second\n");
        assert_eq!(
            fs::read_to_string(directory.join("a.log.1")).unwrap(),
            "first\n"
        );
        fs::remove_dir_all(directory).unwrap();
    }
}
