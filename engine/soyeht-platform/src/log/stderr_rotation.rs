//! A size bound for the log of the engine and of the supervisor.
//!
//! What starts them points the stderr of each at its log file and nothing
//! else ever trims it, so one runaway loop could fill the disk. When stderr is
//! a regular file the program puts a pipe in its place and copies
//! the lines into a [`RotatingFile`] at the same path: at most `keep + 1`
//! files of about `max_bytes` each, rotated only between lines so every record
//! stays a whole JSON line. A slow disk holds back nobody who logs ([`backlog`]).
//! The file and its bound are [`super::rotating`], which
//! the desktop client's own log file uses too.

mod backlog;

use crate::log::{
    self,
    rotating::{KEEP_ROTATED, MAX_BYTES, RotatingFile, append},
};
use backlog::{Backlog, FLUSH_MARKER};
use std::{
    fs::File,
    io::{self, PipeWriter, Write},
    path::PathBuf,
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant},
};

/// The longest a shutdown waits for the copy threads to reach the marker. Their
/// progress depends on nothing outside this process but the disk, so a loaded host only
/// makes the wait longer, never wrong; this bounds a disk that has stopped answering.
const FLUSH_DEADLINE: Duration = Duration::from_secs(10);

#[cfg(unix)]
#[path = "stderr_rotation/unix.rs"]
mod system;
#[cfg(windows)]
#[path = "stderr_rotation/windows.rs"]
mod system;

/// Keeps stderr on the pipe while alive. Dropping it puts the live log file back on stderr and
/// waits until the copy threads have written what the pipe held.
pub struct StderrRotation {
    path: PathBuf,
    original: system::Original,
    writer: PipeWriter,
    flushed: mpsc::Receiver<()>,
}

/// Bounds the log file that the program was started with as its stderr, for as long as the answer
/// is kept. A log that cannot be bounded is used as it is, and says so.
#[must_use]
pub fn bound_stderr() -> Option<StderrRotation> {
    capture_stderr(MAX_BYTES, KEEP_ROTATED).unwrap_or_else(|error| {
        log::failure("log.rotation_unavailable", &error);
        None
    })
}

/// Replaces stderr with a rotating copy when stderr is a regular file.
/// Returns `None` when it is not (a terminal or a pipe needs no bound) or when
/// the platform cannot name the file behind a descriptor.
fn capture_stderr(max_bytes: u64, keep: usize) -> io::Result<Option<StderrRotation>> {
    let original = system::current_stderr()?;
    let target = File::from(original.try_clone()?);
    if !target.metadata()?.is_file() {
        return Ok(None);
    }
    let Some(path) = system::descriptor_path(&target) else {
        return Ok(None);
    };
    let mut log = RotatingFile::open(&path, max_bytes, keep)?;
    let (reader, writer) = io::pipe()?;
    let backlog = Arc::new(Backlog::default());
    let (acknowledge, flushed) = mpsc::channel();
    let filling = Arc::clone(&backlog);
    thread::Builder::new()
        .name("log-pipe".into())
        .spawn(move || {
            // ignored: nowhere to report: stderr is this pipe.
            let _ = filling.fill(reader);
        })?;
    thread::Builder::new().name("log".into()).spawn(move || {
        backlog.drain(&mut log, || {
            // ignored: the sender only wakes a waiting drop, and a drop that finds the
            // thread gone has nothing left to wait for
            let _ = acknowledge.send(());
        });
    })?;
    // Last, so that standard error is never a pipe that nobody reads.
    system::redirect_stderr(&writer)?;
    Ok(Some(StderrRotation {
        path,
        original,
        writer,
        flushed,
    }))
}

impl Drop for StderrRotation {
    fn drop(&mut self) {
        // Off the pipe first, so that no line is written to it after it was read for the last time.
        if let Err(error) = system::restore_stderr(&self.original) {
            log::failure("log.restore_failed", &error);
        }
        let started = Instant::now();
        let drained = flush(&self.writer, &self.flushed, FLUSH_DEADLINE);
        // The original may have been rotated away: what comes next, a program that replaces this
        // one included, goes to the file that has the name now.
        let live = append(&self.path)
            .map(system::Original::from)
            .or_else(|_| self.original.try_clone())
            .and_then(system::keep_stderr);
        if let Err(error) = live {
            log::failure("log.restore_failed", &error);
        }
        if !drained {
            let waited = started.elapsed().as_millis();
            log::event("log.flush_failed", &[("waitedMs", &waited.to_string())]);
        }
    }
}

/// Waits until the copy threads have written everything `writer` carried before this call.
/// The marker travels behind those bytes, so the wait ends when they are in the file, even
/// when a process this one started still holds the pipe open. `false` means one of them
/// is gone or did not answer in `deadline`, or that the system had no thread for the marker.
fn flush(writer: &PipeWriter, flushed: &mpsc::Receiver<()>, deadline: Duration) -> bool {
    // A thread writes the marker so that a pipe nobody drains cannot hold the caller past
    // `deadline`. The marker is shorter than the atomic pipe write, so it stays one line.
    let Ok(mut writer) = writer.try_clone() else {
        return false;
    };
    let writing = thread::Builder::new().spawn(move || {
        // ignored: A failed write means the reading thread is gone; the caller sees that on `flushed`.
        let _ = writer.write_all(FLUSH_MARKER);
    });
    writing.is_ok() && flushed.recv_timeout(deadline).is_ok()
}

#[cfg(test)]
mod tests {
    use super::{backlog::BACKLOG_BYTES, *};
    use crate::{log::rotating::LINE_MAX_BYTES, testing::scratch_dir};
    use serde_json::{Value, json};
    use std::{
        fs,
        io::{Cursor, Read},
        path::Path,
    };

    /// The two threads of the log, until `source` ends.
    fn copy(
        source: impl Read + Send,
        log: &mut RotatingFile,
        flushed: impl FnMut(),
    ) -> io::Result<()> {
        let backlog = Backlog::default();
        thread::scope(|scope| {
            let filling = scope.spawn(|| backlog.fill(source));
            backlog.drain(log, flushed);
            filling.join().unwrap()
        })
    }

    fn pump(source: impl Read + Send, log: &mut RotatingFile) -> io::Result<()> {
        copy(source, log, || ())
    }

    fn records(count: usize) -> Vec<u8> {
        let mut bytes = Vec::new();
        for index in 0..count {
            let record = json!({"event":"engine.test","index":index,"pad":"x".repeat(80)});
            bytes.extend_from_slice(record.to_string().as_bytes());
            bytes.push(b'\n');
        }
        bytes
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    fn sizes(directory: &Path) -> Vec<(String, u64)> {
        let mut found: Vec<_> = fs::read_dir(directory)
            .unwrap()
            .map(|entry| {
                let entry = entry.unwrap();
                (
                    entry.file_name().to_string_lossy().into_owned(),
                    entry.metadata().unwrap().len(),
                )
            })
            .collect();
        found.sort();
        found
    }

    #[test]
    fn an_endless_line_is_cut_instead_of_filling_the_disk() {
        let directory = scratch_dir("stderr");
        let path = directory.join("engine.log");
        let mut log = RotatingFile::open(&path, 1_000_000, 1).unwrap();
        let mut input = vec![b'a'; LINE_MAX_BYTES * 3 + 7];
        input.extend_from_slice(b"\nlast");
        pump(Cursor::new(input), &mut log).unwrap();

        let text = fs::read_to_string(&path).unwrap();
        assert!(text.ends_with("\nlast\n"));
        assert!(text.len() < LINE_MAX_BYTES * 4 + 64, "{} bytes", text.len());
        assert!(text.lines().all(|line| line.len() <= LINE_MAX_BYTES));
        fs::remove_dir_all(directory).unwrap();
    }

    /// Copies `input` into a fresh log at `path` and returns what the file held each time the
    /// copy acknowledged a flush marker.
    fn acknowledged_contents(input: Vec<u8>, path: &Path) -> Vec<String> {
        let mut log = RotatingFile::open(path, 1_000_000, 1).unwrap();
        let mut seen = Vec::new();
        copy(Cursor::new(input), &mut log, || {
            seen.push(fs::read_to_string(path).unwrap());
        })
        .unwrap();
        seen
    }

    #[test]
    fn a_flush_marker_is_not_logged_and_acknowledges_the_lines_before_it() {
        let directory = scratch_dir("stderr");
        let path = directory.join("engine.log");
        let mut input = b"{\"event\":\"before\"}\n".to_vec();
        input.extend_from_slice(FLUSH_MARKER);
        input.extend_from_slice(b"{\"event\":\"after\"}\n");
        let seen = acknowledged_contents(input, &path);
        assert_eq!(seen.len(), 1);
        assert!(seen[0].starts_with("{\"event\":\"before\"}\n"));
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "{\"event\":\"before\"}\n{\"event\":\"after\"}\n"
        );
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_partial_line_glued_to_the_flush_marker_is_kept_and_acknowledged() {
        let directory = scratch_dir("stderr");
        let path = directory.join("engine.log");
        let mut input = b"{\"event\":\"whole\"}\n{\"event\":\"cut-off".to_vec();
        input.extend_from_slice(FLUSH_MARKER);
        input.extend_from_slice(b"{\"event\":\"after\"}\n");
        // The acknowledgement comes after the partial line is in the file.
        let seen = acknowledged_contents(input, &path);
        assert_eq!(seen.len(), 1);
        assert!(
            seen[0].starts_with("{\"event\":\"whole\"}\n{\"event\":\"cut-off\n"),
            "{:?}",
            seen[0]
        );
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "{\"event\":\"whole\"}\n{\"event\":\"cut-off\n{\"event\":\"after\"}\n"
        );
        fs::remove_dir_all(directory).unwrap();
    }

    /// The copy thread starts later than any fixed wait would allow, and another process
    /// holds the pipe open so it never ends: the flush still returns once the records
    /// are in the file, and not before.
    #[test]
    fn a_flush_waits_for_a_late_copy_thread_and_does_not_need_the_pipe_to_end() {
        let directory = scratch_dir("stderr");
        let path = directory.join("engine.log");
        let mut log = RotatingFile::open(&path, 1_000_000, 1).unwrap();
        let (reader, writer) = io::pipe().unwrap();
        let other_holder = writer.try_clone().unwrap();
        let (acknowledge, flushed) = mpsc::channel();
        let late = Duration::from_millis(2_500);
        let copying = thread::spawn(move || {
            thread::sleep(late);
            copy(reader, &mut log, || {
                let _ = acknowledge.send(());
            })
        });
        let mut producer = writer.try_clone().unwrap();
        // Few enough to fit the smallest pipe buffer (4 KiB on Windows, where a write into a full
        // pipe waits for the reader), so writing them does not wait for the late copy thread:
        // the wait under test is the flush's.
        producer.write_all(&records(16)).unwrap();
        let started = std::time::Instant::now();
        assert!(flush(&writer, &flushed, Duration::from_secs(60)));
        assert!(started.elapsed() >= late / 2, "{:?}", started.elapsed());
        let live = fs::read_to_string(&path).unwrap();
        assert!(live.contains("\"index\":15,"), "the last record is kept");
        assert!(!live.contains('\0'));
        // Closing every holder ends the copy thread; the one that was held open is released.
        drop((writer, producer, other_holder));
        copying.join().unwrap().unwrap();
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_flush_reports_a_copy_thread_that_is_gone() {
        let (reader, writer) = io::pipe().unwrap();
        drop(reader);
        let (acknowledge, flushed) = mpsc::channel::<()>();
        drop(acknowledge);
        assert!(!flush(&writer, &flushed, Duration::from_secs(60)));
    }

    /// Records enough to fill the backlog several times.
    const FLOOD: usize = BACKLOG_BYTES / 25;

    /// Checks that `log` holds the records from 0 to `count` in order, but for the ones its own
    /// lines say were lost. Returns how many those are.
    fn lost_of(log: &str, count: usize) -> u64 {
        let (mut next, mut lost) = (0, 0);
        for line in log.lines() {
            let record: Value = serde_json::from_str(line).unwrap();
            if record["event"] == "log.lines_lost" {
                let gap: u64 = record["count"].as_str().unwrap().parse().unwrap();
                next += gap;
                lost += gap;
            } else {
                assert_eq!(
                    record["index"], next,
                    "a line is missing and nothing says so"
                );
                next += 1;
            }
        }
        assert_eq!(next, count as u64, "lines are missing at the end");
        lost
    }

    #[test]
    fn lines_the_disk_is_too_slow_for_are_counted_and_the_flush_is_still_answered() {
        let directory = scratch_dir("stderr");
        let path = directory.join("engine.log");
        let mut log = RotatingFile::open(&path, u64::MAX, 1).unwrap();
        let backlog = Backlog::default();
        let mut input = records(FLOOD);
        input.extend_from_slice(FLUSH_MARKER);
        backlog.fill(Cursor::new(input)).unwrap();

        let mut seen = Vec::new();
        backlog.drain(&mut log, || seen.push(fs::read_to_string(&path).unwrap()));
        assert_eq!(seen.len(), 1);
        assert!(seen[0].len() <= BACKLOG_BYTES + 100, "{}", seen[0].len());
        assert!(lost_of(&seen[0], FLOOD) > 0);
        fs::remove_dir_all(directory).unwrap();
    }

    /// A folder in the place of the older file makes the rotation fail, until it is gone.
    #[test]
    fn a_log_that_was_refused_is_written_again_and_says_what_is_missing() {
        let directory = scratch_dir("stderr");
        let (path, older) = (directory.join("engine.log"), directory.join("engine.log.1"));
        fs::create_dir_all(older.join("in-the-way")).unwrap();
        let mut log = RotatingFile::open(&path, 5_000, 1).unwrap();
        let (first, all) = (records(60), records(80));
        let (reader, writer) = io::pipe().unwrap();
        let mut writer = Some(writer);
        let sent = [&first, FLUSH_MARKER].concat();
        copy(Cursor::new(sent).chain(reader), &mut log, || {
            assert!(fs::metadata(&path).unwrap().len() <= 5_000);
            fs::remove_dir_all(&older).unwrap();
            writer
                .take()
                .unwrap()
                .write_all(&all[first.len()..])
                .unwrap();
        })
        .unwrap();
        let text = [&older, &path].map(|file| fs::read_to_string(file).unwrap());
        assert!(lost_of(&text.concat(), 80) > 0);
        fs::remove_dir_all(directory).unwrap();
    }

    /// The log file is a named pipe that nobody reads, so a write to it waits as on a disk that
    /// has stopped answering.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn a_disk_that_does_not_answer_holds_back_nobody_who_logs() {
        use std::os::unix::{ffi::OsStrExt, fs::OpenOptionsExt};
        let directory = scratch_dir("stderr");
        let path = directory.join("engine.log");
        let name = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
        // SAFETY: `name` is a NUL-terminated path that lives through the call.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        let not_reading = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(&path)
            .unwrap();
        let mut log = RotatingFile::open(&path, u64::MAX, 1).unwrap();
        let (reader, mut writer) = io::pipe().unwrap();
        let copying = thread::spawn(move || copy(reader, &mut log, || ()));

        let (done, finished) = mpsc::channel();
        thread::spawn(move || {
            writer.write_all(&records(FLOOD)).unwrap();
            done.send(()).unwrap();
        });
        finished
            .recv_timeout(Duration::from_secs(60))
            .expect("a line waited for the disk");

        let mut answering = File::open(&path).unwrap();
        drop(not_reading);
        let mut text = String::new();
        answering.read_to_string(&mut text).unwrap();
        copying.join().unwrap().unwrap();
        assert!(lost_of(&text, FLOOD) > 0);
        fs::remove_dir_all(directory).unwrap();
    }

    const CHILD_MARKER: &str = "SOYEHT_LOG_ROTATION_CHILD";

    /// Does nothing on its own. `stderr_flood_is_bounded_end_to_end` runs it as
    /// a child with stderr on a file, the way the launch agent starts the
    /// engine.
    #[test]
    fn stderr_flood_child() {
        if std::env::var_os(CHILD_MARKER).is_none() {
            return;
        }
        let rotation = capture_stderr(10_000, 2).unwrap();
        assert!(rotation.is_some());
        for index in 0..5_000 {
            eprintln!("{}", json!({"event":"engine.child","index":index}));
        }
        drop(rotation);
        eprintln!("{}", json!({"event":"engine.after_drop"}));
        let next = capture_stderr(10_000, 2).unwrap();
        assert!(next.is_some());
        eprintln!("{}", json!({"event":"engine.after_rebind"}));
        drop(next);
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn stderr_flood_is_bounded_end_to_end() {
        let directory = scratch_dir("stderr");
        let path = directory.join("engine.log");
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "log::stderr_rotation::tests::stderr_flood_child",
                "--test-threads=1",
                "--nocapture",
            ])
            .env(CHILD_MARKER, "1")
            .stdout(std::process::Stdio::null())
            .stderr(File::create(&path).unwrap())
            .status()
            .unwrap();
        assert!(status.success());

        let files = sizes(&directory);
        assert_eq!(files.len(), 3, "{files:?}");
        assert!(files.iter().all(|(_, size)| *size <= 10_000), "{files:?}");
        let live = fs::read_to_string(&path).unwrap();
        assert!(live.contains("\"index\":4999"), "the last record is kept");
        assert!(live.contains("\"engine.after_drop\""), "{live}");
        assert!(live.contains("\"engine.after_rebind\""), "{live}");
        fs::remove_dir_all(directory).unwrap();
    }
}
