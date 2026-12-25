//! Helpers for tests that need a file or folder the account cannot reach, or that everybody can,
//! and for measurements that only some systems have.

use crate::process::end_child;
use std::{
    collections::BTreeSet,
    io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicU32, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

/// Held by a test that holds a file lock, and by a test that starts a process. A child that is
/// being started shares every open file until it runs its program, so a lock released while one
/// is starting stays held in the child for a moment, and a test that expects the lock free fails.
#[cfg(test)]
pub(crate) fn serialize_processes() -> std::sync::MutexGuard<'static, ()> {
    static PROCESSES: Mutex<()> = Mutex::new(());
    PROCESSES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Tries `done` until it is true, for up to a minute. A test that expects a lock free right after it was
/// released asks through this: a child another thread is starting still shares the descriptor of the lock
/// until it runs its program, so the first try can find the lock held (`serialize_processes` keeps
/// the tests that know of it apart, not every thread that starts a process).
#[cfg(test)]
pub(crate) fn eventually(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !done() {
        assert!(Instant::now() < deadline, "{what}");
        thread::sleep(Duration::from_millis(5));
    }
}

/// `path`, when it is written as an absolute Unix path, as an absolute path of this system:
/// Windows needs a drive before a path is absolute, and writes its separators another way. Any
/// other text is the path as it is.
pub fn rooted(path: &str) -> PathBuf {
    if cfg!(windows) && path.starts_with('/') {
        PathBuf::from(format!("C:{}", path.replace('/', "\\")))
    } else {
        PathBuf::from(path)
    }
}

/// A new, empty directory in the system's temporary folder for the test called `name`; it is
/// unique to this process and call. The
/// test removes it when it ends.
///
/// A directory that cannot be made is logged by kind and still returned: the first use of it in
/// the test fails with the real error.
pub fn scratch_dir(name: &str) -> PathBuf {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let directory = std::env::temp_dir().join(format!(
        "soyeht-platform-{name}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    // What a killed run with the same process id left is cleared; a directory that is not there
    // is what was wanted.
    if let Err(error) = std::fs::remove_dir_all(&directory)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        crate::log::failure("platform.scratch_dir_failed", &error);
    }
    if let Err(error) = std::fs::create_dir_all(&directory) {
        crate::log::failure("platform.scratch_dir_failed", &error);
    }
    directory
}

/// Takes every permission away from `path`, the way macOS protects a Photos library. Undo it
/// with [`allow_owner`] before removing the folder.
pub fn deny_everyone(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o000))
    }
    #[cfg(windows)]
    icacls(path, &["/deny", "*S-1-1-0:(OI)(CI)(F)"])
}

/// Gives `path` back to its owner after [`deny_everyone`]. It does nothing to a path that was
/// never denied.
pub fn allow_owner(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
    }
    #[cfg(windows)]
    icacls(path, &["/remove:d", "*S-1-1-0"])
}

/// Lets every local user read the file at `path`.
pub fn expose_to_everyone(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o644))
    }
    #[cfg(windows)]
    icacls(path, &["/grant", "*S-1-1-0:R"])
}

/// The 1, 5 and 15 minute load averages, where the system has them; Windows does not.
pub fn load_average() -> Option<[f64; 3]> {
    #[cfg(unix)]
    {
        let mut averages = [0.0; 3];
        // SAFETY: `averages` remains alive and writable for the call, and the supplied element
        // count exactly matches the three-element buffer.
        let count = unsafe { libc::getloadavg(averages.as_mut_ptr(), averages.len() as i32) };
        (count == averages.len() as i32).then_some(averages)
    }
    #[cfg(windows)]
    None
}

/// How long the calling thread has been ready to run and waiting for a processor since it began,
/// where the system says; only Linux does.
pub fn run_queue_delay() -> Option<Duration> {
    let Ok(statistics) = std::fs::read_to_string("/proc/thread-self/schedstat") else {
        return None;
    };
    // The time on a processor, the time waiting for one (both in nanoseconds) and the turns taken.
    let waiting = statistics.split_whitespace().nth(1)?;
    waiting
        .parse()
        .map_or(None, |nanos| Some(Duration::from_nanos(nanos)))
}

/// The most a test deadline grows under load: the ratio between the base and the ceiling of the
/// duplication scan's deadline (`scripts/quality_core.py`).
const LOAD_FACTOR_CEILING: f64 = 6.0;

/// `quiet`, the longest a test waits for something on an idle machine, grown with the one-minute
/// load per core up to six times, so a loaded host is given time and a real hang still fails. A
/// system with no load average (Windows) keeps `quiet`. Wait for something observable with it; it
/// is not a substitute for one.
pub fn load_scaled(quiet: Duration) -> Duration {
    let cores = thread::available_parallelism().map_or(1, std::num::NonZero::get);
    let load = load_average().map_or(0.0, |averages| averages[0]);
    scaled(quiet, load, cores)
}

fn scaled(quiet: Duration, load: f64, cores: usize) -> Duration {
    quiet.mul_f64((load / cores as f64).clamp(1.0, LOAD_FACTOR_CEILING))
}

#[cfg(windows)]
fn icacls(path: &Path, arguments: &[&str]) -> io::Result<()> {
    std::process::Command::new("icacls")
        .arg(path)
        .args(arguments)
        .stdout(std::process::Stdio::null())
        .status()?
        .success()
        .then_some(())
        .ok_or_else(|| io::Error::other("icacls failed"))
}

/// Whether a process with this id exists and has not ended (an ended one that nobody has reaped
/// yet has). A test asks it of a process it started.
///
/// # Errors
/// The error of the system when it cannot be asked.
pub fn is_running(pid: u32) -> io::Result<bool> {
    #[cfg(unix)]
    {
        let asked = Command::new("ps")
            .args(["-o", "stat=", "-p", &pid.to_string()])
            .output()?;
        let state = String::from_utf8_lossy(&asked.stdout);
        Ok(!state.trim().is_empty() && !state.trim().starts_with('Z'))
    }
    #[cfg(windows)]
    {
        let listing = Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
            .output()?;
        Ok(String::from_utf8_lossy(&listing.stdout).contains(&format!("\"{pid}\"")))
    }
}

/// The binary called `name` that was built next to `reference` (a `CARGO_BIN_EXE_*` path);
/// Windows adds the `.exe`. The path is canonical: a program finds its own neighbours by the path
/// the system gives it, with the links resolved on Linux, and a build folder can be reached
/// through a link. A test that compares the two starts its program by this path as well, because
/// macOS gives a program the path it was started by.
pub fn sibling_binary(reference: &str, name: &str) -> PathBuf {
    // The file is canonicalized and not its folder, so a `reference` that is itself a link leads to
    // the folder of the program it names.
    // One that is not there is named as it was given, and the test that starts it reports it.
    crate::fs::canonicalize(Path::new(reference))
        .unwrap_or_else(|_| reference.into())
        .with_file_name(name)
        .with_extension(std::env::consts::EXE_EXTENSION)
}

/// The longest [`warm_up`] waits for a program that does not end by itself.
const WARM_UP_DEADLINE: Duration = Duration::from_secs(120);

/// Runs `binary` once with an argument it does not know, the first time this process asks, and
/// returns how long that took (zero when it already ran).
///
/// The first run of a program the linker just wrote is slow where the system assesses new
/// executables before it lets them run: about a second for the engine, and seconds more when
/// many test processes start new programs at once, as a merge gate does on a loaded Mac. Later
/// runs take milliseconds. A test that starts a program and waits for it to be ready under a
/// deadline calls this first, so the deadline measures the program and not the assessment.
/// Every program of this repository exits at once on an unknown argument.
pub fn warm_up(binary: &Path) -> Duration {
    static WARMED: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());
    // Held while the program runs: a second caller for the same program waits for the first
    // instead of starting another assessment.
    let mut warmed = WARMED.lock().unwrap_or_else(PoisonError::into_inner);
    let started = Instant::now();
    if !warmed.insert(binary.to_owned()) {
        return Duration::ZERO;
    }
    // A program that cannot start is reported by the test that starts it for real.
    if let Ok(mut child) = Command::new(binary)
        .arg("--warm-up")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        while matches!(child.try_wait(), Ok(None)) {
            if started.elapsed() > WARM_UP_DEADLINE {
                // It exits or is already gone; either way nothing is left to wait for.
                end_child(&mut child);
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
    }
    started.elapsed()
}

/// Holds the caller for as long as the file `marker` exists, and says so first in a file beside it
/// (see [`Held::reached`]). A program under test calls it where a slow system would keep it
/// waiting. The test decides when the wait ends, by what it has seen happen meanwhile, so no clock
/// says how slow is slow enough. The marker names its hold, so one hold can follow another: what
/// waited for the first goes on, and what reached the first says nothing about the second.
pub fn wait_while_held(marker: &Path, what: &str) {
    let Ok(hold) = std::fs::read(marker) else {
        return;
    };
    if let Err(error) = std::fs::write(marker.with_extension(what), &hold) {
        crate::log::failure("platform.hold_not_reported", &error);
    }
    while std::fs::read(marker).is_ok_and(|now| now == hold) {
        thread::sleep(Duration::from_millis(2));
    }
}

/// The test's side of [`wait_while_held`]: whatever gets there waits until this is dropped.
pub struct Held {
    marker: PathBuf,
    /// The content of the marker, different for every hold of this process.
    hold: String,
}

impl Held {
    /// # Errors
    /// The error of the system when the marker cannot be written.
    pub fn at(marker: PathBuf) -> io::Result<Self> {
        static HOLDS: AtomicU32 = AtomicU32::new(0);
        let hold = format!("hold {}", HOLDS.fetch_add(1, Ordering::Relaxed));
        // Renamed into place, so nobody reads a marker without its content.
        let written = marker.with_extension("written");
        std::fs::write(&written, &hold)?;
        std::fs::rename(&written, &marker)?;
        Ok(Self { marker, hold })
    }

    /// Whether the program is waiting at the place it calls `what`.
    pub fn reached(&self, what: &str) -> bool {
        std::fs::read_to_string(self.marker.with_extension(what)).is_ok_and(|at| at == self.hold)
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        if let Err(error) = std::fs::remove_file(&self.marker) {
            crate::log::failure("platform.hold_not_released", &error);
        }
    }
}

/// The soft limit of open files of this process.
///
/// # Errors
/// The error of the system when it cannot say.
#[cfg(unix)]
pub fn open_files_limit() -> io::Result<u64> {
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: `limit` is valid and writable for the call, which only fills it in.
    let done = unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) };
    if done != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(limit.rlim_cur)
}

/// Lowers the soft limit of open files of this process to `soft` (or the hard limit, when that is
/// lower), as a service the system started has it. The programs this process starts inherit it.
///
/// # Errors
/// The error of the system when it refuses.
#[cfg(unix)]
pub fn lower_open_files_limit(soft: u64) -> io::Result<()> {
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: `limit` is valid and writable for the call, which only fills it in.
    if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) } != 0 {
        return Err(io::Error::last_os_error());
    }
    limit.rlim_cur = soft.min(limit.rlim_max);
    // SAFETY: `limit` is valid for the call, which only reads it; a soft limit may always drop.
    if unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &limit) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_test_deadline_grows_with_the_load_per_core_and_stops_at_six_times() {
        let quiet = Duration::from_secs(10);
        assert_eq!(scaled(quiet, 0.0, 8), quiet);
        assert_eq!(scaled(quiet, 8.0, 8), quiet);
        assert_eq!(scaled(quiet, 20.0, 8), Duration::from_secs(25));
        assert_eq!(scaled(quiet, 500.0, 8), Duration::from_secs(60));
    }

    #[test]
    fn a_held_caller_says_so_and_goes_on_only_when_it_is_let_go() {
        let directory = scratch_dir("held");
        let marker = directory.join("hold");
        wait_while_held(&marker, "write");
        let held = Held::at(marker.clone()).unwrap();
        assert!(!held.reached("write"), "nothing waited before the hold");
        let waited = marker.clone();
        let waiting = thread::spawn(move || wait_while_held(&waited, "write"));
        eventually("the caller never said it waits", || held.reached("write"));
        assert!(!waiting.is_finished() && !held.reached("read"));
        drop(held);
        let again = Held::at(marker).unwrap();
        waiting.join().unwrap();
        assert!(!again.reached("write"), "that was the hold before");
        drop(again);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_binary_next_to_one_reached_through_a_link_has_its_canonical_path() {
        let directory = scratch_dir("sibling");
        let (built, link) = (directory.join("built"), directory.join("link"));
        std::fs::create_dir(&built).unwrap();
        std::fs::write(built.join("one"), "").unwrap();
        std::os::unix::fs::symlink(&built, &link).unwrap();
        let other = sibling_binary(link.join("one").to_str().unwrap(), "other");
        let expected = crate::fs::canonicalize(&built).unwrap().join("other");
        std::fs::remove_dir_all(directory).unwrap();
        assert_eq!(other, expected);
    }

    #[test]
    fn the_wait_for_a_processor_is_known_where_the_kernel_counts_it_and_never_shrinks() {
        let before = run_queue_delay();
        // A Linux kernel built without the count, or a sandbox that hides it, has no such file.
        let counted = Path::new("/proc/thread-self/schedstat").exists();
        assert_eq!(before.is_some(), counted);
        thread::yield_now();
        assert!(run_queue_delay() >= before);
    }
}
