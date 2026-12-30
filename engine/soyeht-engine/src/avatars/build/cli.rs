//! The program that builds: `soyeht-avatar-build`, which the engine ships next to itself. It is a
//! program of its own because it loads the ONNX Runtime, which neither the engine nor `soyeht` does.

use super::kind_named;
use crate::agents::mcp::sibling_executable;
use crate::avatar_builder::{
    AvatarBuilder, BuildError, BuildJob, BuildReport, Built, Framed, FramesJob, Installed,
    ModelState, ModelsRead, Step,
};
use serde_json::Value;
use soyeht_platform::{fs::read_regular_under, log};
use soyeht_process::Limits;
use soyeht_protocol::{AvatarPackageFile, limits};
use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

/// How long a build may run before it is ended; it takes seconds, so this is a stuck one.
pub(super) const BUILD_DEADLINE: Duration = Duration::from_secs(600);
/// How often the progress file is read while the program runs.
const POLL: Duration = Duration::from_millis(100);
/// How long an install of the runtime and the models may run before it is ended: three downloads.
const INSTALL_DEADLINE: Duration = Duration::from_secs(1800);
/// How long the program may take to say what is installed: it reads and checks five files.
const STATUS_DEADLINE: Duration = Duration::from_secs(60);
/// The most a progress file may hold: one step is a few dozen bytes.
const PROGRESS_BYTES: u64 = 1024;
/// What the program may print on standard output: its report.
const REPORT_BYTES: usize = 256 * 1024;

/// Builds with `soyeht-avatar-build`; `program` is where it is when it is not next to the engine (a test), and
/// `deadline` is how long it may run.
pub(crate) struct CliBuilder {
    program: Option<PathBuf>,
    deadline: Duration,
    /// How long an install of the runtime and the models may run.
    install_deadline: Duration,
    /// Where `soyeht` is when it is not next to the engine (a test), which makes the frames.
    pub(super) frames_program: Option<PathBuf>,
    /// How long one edit of the image provider may take.
    pub(super) frame_deadline: Duration,
}

impl Default for CliBuilder {
    fn default() -> Self {
        Self {
            program: None,
            deadline: BUILD_DEADLINE,
            install_deadline: INSTALL_DEADLINE,
            frames_program: None,
            frame_deadline: super::frames::FRAME_DEADLINE,
        }
    }
}

/// The file of the program `name`, which the engine ships next to itself: `None` when it is not there.
pub(super) fn program(name: &str) -> Option<PathBuf> {
    match sibling_executable(name) {
        Ok(path) if path.is_file() => Some(path),
        Ok(_) => None,
        Err(error) => {
            log::failure("engine.avatar_program_unknown", &error);
            None
        }
    }
}

/// How long a program may run: `deadline`, or what is left of the job's own time when that is less.
/// A job whose time is over runs nothing and is `timed_out`.
pub(super) fn within(
    deadline: Duration,
    ends_at: Instant,
) -> std::result::Result<Duration, &'static str> {
    let left = ends_at.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return Err("timed_out");
    }
    Ok(deadline.min(left))
}

/// The step the progress file holds, when it holds one: the program writes it whole, in one rename.
fn step_of(file: &Path) -> Option<Step> {
    // The file is read as a regular file under its folder (a link is refused) and at most a small
    // size: a program that outlived its build cannot make the engine read more.
    let (folder, name) = (file.parent()?, file.file_name()?);
    let Ok(bytes) = read_regular_under(folder, Path::new(name), PROGRESS_BYTES) else {
        return None;
    };
    let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
        return None;
    };
    let stage = value["stage"].as_str()?;
    let (done, total) = (value["done"].as_u64()?, value["total"].as_u64()?);
    (!stage.is_empty() && stage.chars().count() <= limits::AVATAR_BUILD_STAGE_CHARS && total >= 1)
        .then(|| Step {
            stage: stage.to_owned(),
            done: u32::try_from(done).unwrap_or(u32::MAX),
            total: u32::try_from(total).unwrap_or(u32::MAX),
        })
}

/// The kind, and the frame it is about, in the last line of standard error that says one
/// (`{"error": ..., "kind": ..., "frame": ...}`).
fn failure_of(stderr: &[u8]) -> BuildError {
    let line = String::from_utf8_lossy(stderr)
        .lines()
        .rev()
        .flat_map(serde_json::from_str::<Value>)
        .find(|value| value["kind"].is_string());
    let Some(line) = line else {
        return "build_failed".into();
    };
    BuildError {
        kind: kind_named(line["kind"].as_str().unwrap_or_default()),
        frame: line["frame"].as_str().map(str::to_owned),
    }
}

fn report_of(stdout: &[u8]) -> Option<BuildReport> {
    let Ok(value) = serde_json::from_slice::<Value>(stdout) else {
        return None;
    };
    let files = value["files"]
        .as_array()?
        .iter()
        .map(|file| {
            Some(AvatarPackageFile {
                path: file["path"].as_str()?.to_owned(),
                bytes: file["bytes"].as_u64()?.to_string(),
                sha256: file["sha256"].as_str()?.to_owned(),
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(BuildReport {
        hash: value["hash"].as_str()?.to_owned(),
        files,
    })
}

fn models_of(stdout: &[u8]) -> Option<Vec<ModelState>> {
    let Ok(value) = serde_json::from_slice::<Value>(stdout) else {
        return None;
    };
    value["models"]
        .as_array()?
        .iter()
        .map(|model| {
            Some(ModelState {
                id: model["id"].as_str()?.to_owned(),
                bytes: model["bytes"].as_u64(),
                installed: model["installed"].as_bool()?,
                reason: model["reason"].as_str().map(str::to_owned),
            })
        })
        .collect()
}

/// Raises the flag when it goes out of scope, a panic included.
struct RaiseOnDrop<'a>(&'a AtomicBool);

impl Drop for RaiseOnDrop<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

/// Calls `step` for each new step the progress file shows, until `stop` is raised and once more.
fn watch(file: &Path, stop: &AtomicBool, step: &(dyn Fn(Step) + Sync)) {
    let mut last: Option<(String, u32)> = None;
    let mut look = || {
        if let Some(now) = step_of(file)
            && last.as_ref() != Some(&(now.stage.clone(), now.done))
        {
            last = Some((now.stage.clone(), now.done));
            step(now);
        }
    };
    while !stop.load(Ordering::Acquire) {
        look();
        thread::sleep(POLL);
    }
    look();
}

/// `program --data-dir DATA avatar WORDS`, which the engine's frame making asks of the `soyeht`
/// command line: the command is made here, beside the bounded runner that runs it, and run as
/// `run_program` runs every program.
pub(super) fn run_avatar_words<T>(
    program: PathBuf,
    data: &Path,
    words: &[&str],
    limits: Limits,
    what: &str,
    read: impl FnOnce(&[u8]) -> Option<T>,
) -> std::result::Result<T, BuildError> {
    let mut command = Command::new(program);
    command.arg("--data-dir").arg(data).arg("avatar");
    command.args(words);
    run_program(command, limits, None, what, read)
}

/// Runs the program on this thread, which is the one the bounded runner checks, with a thread beside
/// it that reads the steps from `progress_file` (when there is one), and turns how it ended into
/// what `read` makes of its output or why it failed. `what` names the job in the log.
pub(super) fn run_program<T>(
    command: Command,
    limits: Limits,
    watched: Option<(&Path, &(dyn Fn(Step) + Sync))>,
    what: &str,
    read: impl FnOnce(&[u8]) -> Option<T>,
) -> std::result::Result<T, BuildError> {
    // A run before this one may have left its last step there.
    if let Some((file, _)) = watched {
        super::remove(file);
    }
    let stop = AtomicBool::new(false);
    let ran = thread::scope(|scope| {
        let watcher = watched.map(|(file, step)| scope.spawn(|| watch(file, &stop, step)));
        // Raised when the run ends or unwinds, so the watcher never outlives it.
        let _raise = RaiseOnDrop(&stop);
        let ran = soyeht_process::run(command, limits);
        stop.store(true, Ordering::Release);
        if watcher.is_some_and(|watcher| watcher.join().is_err()) {
            log::event("engine.avatar_steps_stopped", &[("job", what)]);
        }
        ran
    });
    match ran {
        Ok(output) if output.success() => read(&output.stdout).ok_or_else(|| {
            log::event("engine.avatar_report_unreadable", &[("job", what)]);
            "build_failed".into()
        }),
        Ok(output) => Err(failure_of(&output.stderr)),
        Err(soyeht_process::Error::TimedOut { .. }) => Err("timed_out".into()),
        Err(error) => {
            log::failure("engine.avatar_program_failed", &error);
            Err("build_failed".into())
        }
    }
}

impl AvatarBuilder for CliBuilder {
    fn build(&self, job: &BuildJob, step: &(dyn Fn(Step) + Sync)) -> Built {
        let mut command = Command::new(self.program_file()?);
        command.args(soyeht_avatar::build_arguments(
            &job.data,
            &job.source,
            &job.frames,
            &job.out,
            &job.progress_file,
        ));
        let limits = Limits::new(within(self.deadline, job.ends_at)?, REPORT_BYTES);
        let watched = Some((job.progress_file.as_path(), step));
        run_program(command, limits, watched, "build", report_of)
    }

    fn models(&self, data: &Path) -> ModelsRead {
        let mut command = Command::new(self.program_file()?);
        command
            .arg("--data-dir")
            .arg(data)
            .args(["models", "status"]);
        let limits = Limits::new(STATUS_DEADLINE, REPORT_BYTES);
        run_program(command, limits, None, "models", models_of).map_err(|error| error.kind)
    }

    fn make_frames(&self, job: &FramesJob, step: &(dyn Fn(Step) + Sync)) -> Framed {
        self.frames(job, step)
    }

    fn remake_frame(&self, job: &FramesJob, frame: &str, attempt: u32) -> Installed {
        self.remake(job, frame, attempt)
    }

    fn install_models(
        &self,
        data: &Path,
        progress: &Path,
        step: &(dyn Fn(Step) + Sync),
    ) -> ModelsRead {
        let mut command = Command::new(self.program_file()?);
        command
            .arg("--data-dir")
            .arg(data)
            .args(["models", "install", "--progress-file"])
            .arg(progress);
        let limits = Limits::new(self.install_deadline, REPORT_BYTES);
        run_program(
            command,
            limits,
            Some((progress, step)),
            "install",
            models_of,
        )
        .map_err(|error| error.kind)
    }
}

impl CliBuilder {
    fn program_file(&self) -> std::result::Result<PathBuf, &'static str> {
        self.program
            .clone()
            .or_else(|| program("soyeht-avatar-build"))
            .ok_or("build_program_missing")
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::immutable_file::hex_digest;
    use std::{os::unix::fs::PermissionsExt, sync::Mutex};

    /// A program that plays `soyeht-avatar-build build`: the arguments are the engine's, so the
    /// output folder is `${9}` and the progress file `${11}`.
    fn program(folder: &Path, body: &str) -> CliBuilder {
        let path = folder.join("soyeht-stand-in");
        std::fs::write(&path, format!("#!/bin/sh\n{body}")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        CliBuilder {
            program: Some(path),
            deadline: Duration::from_secs(60),
            install_deadline: Duration::from_secs(60),
            frames_program: None,
            frame_deadline: Duration::from_secs(60),
        }
    }

    fn scratch() -> crate::test_paths::Folder {
        crate::test_paths::scratch_folder("cli-builder")
    }

    fn job(folder: &Path) -> BuildJob {
        BuildJob {
            data: folder.to_owned(),
            source: folder.join("source.png"),
            frames: folder.to_owned(),
            out: folder.join("out"),
            progress_file: folder.join("progress.json"),
            ends_at: Instant::now() + Duration::from_secs(60),
        }
    }

    fn failed_with(builder: &CliBuilder, folder: &Path) -> Option<&'static str> {
        builder
            .build(&job(folder), &|_| ())
            .err()
            .map(|error| error.kind)
    }

    #[cfg(unix)]
    #[test]
    fn a_progress_file_that_is_a_link_or_larger_than_a_step_is_not_read() {
        let folder = scratch();
        let real = folder.join("real.json");
        std::fs::write(&real, br#"{"stage":"frame","done":1,"total":3}"#).unwrap();
        let file = folder.join("progress.json");
        std::os::unix::fs::symlink(&real, &file).unwrap();
        assert!(step_of(&file).is_none());
        std::fs::remove_file(&file).unwrap();
        std::fs::write(&file, br#"{"stage":"frame","done":1,"total":3}"#).unwrap();
        assert!(step_of(&file).is_some());
        let long = format!(
            r#"{{"stage":"frame","done":1,"total":3,"x":"{}"}}"#,
            "a".repeat(2000)
        );
        std::fs::write(&file, long).unwrap();
        assert!(step_of(&file).is_none());
    }

    #[test]
    fn the_steps_in_the_progress_file_are_each_seen_while_the_program_runs_and_its_report_is_read()
    {
        let folder = scratch();
        // The program writes a step and waits for a file the test makes when it has seen it, so
        // no step can be missed or doubled however slow the host is.
        let waiting = "P=\"${11}\"\nD=$(dirname \"$P\")\n\
            wait_for() { n=0; while [ ! -f \"$1\" ] && [ $n -lt 400 ]; do sleep 0.05; n=$((n+1)); done; }\n\
            printf '{\"stage\":\"frame\",\"done\":1,\"total\":3}' > \"$P\"\nwait_for \"$D/go1\"\n\
            printf '{\"stage\":\"mesh\",\"done\":2,\"total\":3}' > \"$P\"\nwait_for \"$D/go2\"\n";
        let report = format!(
            "mkdir -p \"${{9}}\"\nprintf '{{}}' > \"${{9}}/avatar.json\"\n\
             echo '{{\"hash\":\"{h}\",\"files\":[{{\"path\":\"avatar.json\",\"bytes\":2,\"sha256\":\"{s}\"}}]}}'\n",
            h = "a".repeat(64),
            s = hex_digest(b"{}"),
        );
        let builder = program(&folder, &format!("{waiting}{report}"));
        let seen = Mutex::new(Vec::new());
        let go = folder.to_owned();
        let report = builder
            .build(&job(&folder), &|step| {
                go_on(&go, &step);
                seen.lock().unwrap().push((step.stage, step.done));
            })
            .unwrap();
        assert_eq!(report.hash, "a".repeat(64));
        assert_eq!(report.files.len(), 1);
        assert_eq!(report.files[0].sha256, hex_digest(b"{}"));
        assert_eq!(
            *seen.lock().unwrap(),
            [("frame".to_owned(), 1), ("mesh".to_owned(), 2)],
            "each step once, in order"
        );
    }

    #[test]
    fn a_program_that_fails_gives_the_kind_in_its_last_line_of_errors() {
        let folder = scratch();
        for (kind, named) in [("no_face", "no_face"), ("a made up kind", "build_failed")] {
            let body = format!(
                "echo 'noise' >&2\necho '{{\"error\":\"a message\",\"kind\":\"{kind}\"}}' >&2\nexit 1\n"
            );
            assert_eq!(failed_with(&program(&folder, &body), &folder), Some(named));
        }
        // No line that says a kind: the program's own word is nothing to go by.
        let plain = program(&folder, "echo 'it broke' >&2\nexit 3\n");
        assert_eq!(failed_with(&plain, &folder), Some("build_failed"));
    }

    #[test]
    fn a_program_that_runs_too_long_prints_too_much_or_reports_nonsense_is_a_failed_build() {
        let folder = scratch();
        let slow = CliBuilder {
            deadline: Duration::from_secs(1),
            ..program(&folder, "sleep 30\n")
        };
        assert_eq!(failed_with(&slow, &folder), Some("timed_out"));
        let loud = program(&folder, "head -c 400000 /dev/zero | tr '\\0' a\n");
        assert_eq!(failed_with(&loud, &folder), Some("build_failed"));
        let nonsense = program(&folder, "echo 'not a report'\n");
        assert_eq!(failed_with(&nonsense, &folder), Some("build_failed"));
        let incomplete = program(
            &folder,
            "echo '{\"hash\":\"a\",\"files\":[{\"path\":\"x\"}]}'\n",
        );
        assert_eq!(failed_with(&incomplete, &folder), Some("build_failed"));
    }

    #[test]
    fn a_program_that_is_not_there_is_named_and_one_that_cannot_start_is_a_failed_build() {
        let folder = scratch();
        // The test program has no `soyeht-avatar-build` next to it, as an engine installed wrongly has none.
        let none = CliBuilder::default();
        assert_eq!(failed_with(&none, &folder), Some("build_program_missing"));
        let broken = CliBuilder {
            program: Some(folder.join("not-there")),
            deadline: BUILD_DEADLINE,
            install_deadline: INSTALL_DEADLINE,
            frames_program: None,
            frame_deadline: crate::avatars::build::frames::FRAME_DEADLINE,
        };
        assert_eq!(failed_with(&broken, &folder), Some("build_failed"));
    }

    #[test]
    fn the_models_are_read_from_what_the_program_says_and_a_failure_gives_its_kind() {
        let folder = scratch();
        let said = "echo '{\"models\":[{\"id\":\"onnxruntime\",\"bytes\":16,\"installed\":true},\
            {\"id\":\"face-detector\",\"bytes\":418475,\"installed\":false},\
            {\"id\":\"x\",\"installed\":false,\"reason\":\"unsupported\"}]}'\n";
        let models = program(&folder, said).models(&folder).unwrap();
        assert_eq!(
            models,
            [
                ModelState {
                    id: "onnxruntime".into(),
                    bytes: Some(16),
                    installed: true,
                    reason: None
                },
                ModelState {
                    id: "face-detector".into(),
                    bytes: Some(418_475),
                    installed: false,
                    reason: None
                },
                ModelState {
                    id: "x".into(),
                    bytes: None,
                    installed: false,
                    reason: Some("unsupported".into())
                },
            ]
        );
        // Nonsense is a failed read, and a kind in the last line of errors is that kind.
        assert_eq!(
            program(&folder, "echo nonsense\n").models(&folder),
            Err("build_failed")
        );
        let broken = "echo '{\"error\":\"x\",\"kind\":\"unsupported\"}' >&2\nexit 1\n";
        assert_eq!(program(&folder, broken).models(&folder), Err("unsupported"));
        assert_eq!(
            CliBuilder::default().models(&folder),
            Err("build_program_missing")
        );
    }

    /// Tells the stand-in program that `step` was seen, so it goes on to its next one.
    fn go_on(folder: &Path, step: &Step) {
        std::fs::write(folder.join(format!("go{}", step.done)), b"").unwrap();
    }

    /// What the program prints when an install ends: what is installed.
    const LISTING: &str = "echo '{\"models\":[{\"id\":\"onnxruntime\",\"installed\":true}]}'\n";

    #[test]
    fn an_install_shows_each_step_of_the_progress_file_once_and_a_failure_gives_its_kind() {
        let folder = scratch();
        // The arguments are the engine's: the progress file is `${6}`.
        let waiting = "P=\"${6}\"\nD=$(dirname \"$P\")\n\
            wait_for() { n=0; while [ ! -f \"$1\" ] && [ $n -lt 400 ]; do sleep 0.05; n=$((n+1)); done; }\n\
            printf '{\"stage\":\"onnxruntime\",\"done\":0,\"total\":3}' > \"$P\"\nwait_for \"$D/go0\"\n\
            printf '{\"stage\":\"face-landmarker\",\"done\":2,\"total\":3}' > \"$P\"\nwait_for \"$D/go2\"\n";
        let progress = folder.join("progress.json");
        let seen = Mutex::new(Vec::new());
        let go = folder.to_owned();
        let installed = program(&folder, &format!("{waiting}{LISTING}")).install_models(
            &folder,
            &progress,
            &|step| {
                go_on(&go, &step);
                seen.lock()
                    .unwrap()
                    .push((step.stage, step.done, step.total));
            },
        );
        // What the program prints when it ends is what is installed, read once.
        assert_eq!(installed.unwrap().len(), 1);
        assert_eq!(
            *seen.lock().unwrap(),
            [
                ("onnxruntime".to_owned(), 0, 3),
                ("face-landmarker".to_owned(), 2, 3)
            ]
        );
        let failing = "echo '{\"error\":\"x\",\"kind\":\"model_download\"}' >&2\nexit 1\n";
        let failed = program(&folder, failing).install_models(&folder, &progress, &|_| ());
        assert_eq!(failed, Err("model_download"));
        let slow = CliBuilder {
            install_deadline: Duration::from_secs(1),
            ..program(&folder, "sleep 30\n")
        };
        assert_eq!(
            slow.install_models(&folder, &progress, &|_| ()),
            Err("timed_out")
        );
    }

    #[test]
    fn a_stale_progress_file_is_removed_before_each_run() {
        let folder = scratch();
        let job = job(&folder);
        std::fs::write(&job.progress_file, br#"{"stage":"old","done":2,"total":3}"#).unwrap();
        let seen = Mutex::new(Vec::new());
        let builder = program(&folder, "exit 1\n");
        let _err = builder.build(&job, &|step| seen.lock().unwrap().push(step.stage));
        assert!(seen.lock().unwrap().is_empty());
        assert!(!job.progress_file.exists());
    }

    #[test]
    fn the_kind_and_the_frame_come_from_the_last_line_of_errors_that_says_a_kind() {
        let said = |text: &str| failure_of(text.as_bytes());
        let both = said("noise\n{\"error\":\"x\",\"kind\":\"lips_outside\",\"frame\":\"A\"}\n");
        assert_eq!(
            (both.kind, both.frame.as_deref()),
            ("lips_outside", Some("A"))
        );
        let only_kind = said("{\"error\":\"x\",\"kind\":\"face_too_small\"}\nmore noise\n");
        assert_eq!((only_kind.kind, only_kind.frame), ("face_too_small", None));
        // A word that is not a kind is the generic one, and no line at all is too.
        assert_eq!(
            said("{\"kind\":\"nope\",\"frame\":\"A\"}").kind,
            "build_failed"
        );
        assert_eq!(said("no json here").kind, "build_failed");
    }
}
