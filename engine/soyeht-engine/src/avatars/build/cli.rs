//! The program that builds: `soyeht-avatar-build`, which the engine ships next to itself. It is a
//! program of its own because it loads the ONNX Runtime, which neither the engine nor `soyeht` does.

use super::kind_named;
use crate::agents::mcp::sibling_executable;
use crate::avatar_builder::{AvatarBuilder, BuildJob, BuildReport, Step};
use serde_json::Value;
use soyeht_platform::{fs::read_regular_under, log};
use soyeht_process::Limits;
use soyeht_protocol::{AvatarPackageFile, avatar_build, limits};
use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::Duration,
};

/// How long a build may run before it is ended; it takes seconds, so this is a stuck one.
const DEADLINE: Duration = Duration::from_secs(600);
/// How often the progress file is read while the program runs.
const POLL: Duration = Duration::from_millis(100);
/// The most a progress file may hold: one step is a few dozen bytes.
const PROGRESS_BYTES: u64 = 1024;
/// What the program may print on standard output: its report.
const REPORT_BYTES: usize = 256 * 1024;

/// Builds with `soyeht-avatar-build`; `program` is where it is when it is not next to the engine (a test), and
/// `deadline` is how long it may run.
pub(crate) struct CliBuilder {
    program: Option<PathBuf>,
    deadline: Duration,
}

impl Default for CliBuilder {
    fn default() -> Self {
        Self {
            program: None,
            deadline: DEADLINE,
        }
    }
}

/// The program's file: `soyeht-avatar-build` in the folder of the engine's own executable.
fn program() -> Option<PathBuf> {
    match sibling_executable("soyeht-avatar-build") {
        Ok(path) if path.is_file() => Some(path),
        Ok(_) => None,
        Err(error) => {
            log::failure("engine.avatar_build_program_unknown", &error);
            None
        }
    }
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

/// The kind in the last line of standard error that says one (`{"error": ..., "kind": ...}`).
fn failure_kind(stderr: &[u8]) -> &'static str {
    String::from_utf8_lossy(stderr)
        .lines()
        .rev()
        .flat_map(serde_json::from_str::<Value>)
        .find_map(|value| value["kind"].as_str().map(kind_named))
        .unwrap_or(avatar_build::FAILURE_BUILD_FAILED)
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

impl AvatarBuilder for CliBuilder {
    fn build(&self, job: &BuildJob, step: &(dyn Fn(Step) + Sync)) -> crate::avatar_builder::Built {
        let program = self
            .program
            .clone()
            .or_else(program)
            .ok_or(avatar_build::FAILURE_BUILD_PROGRAM_MISSING)?;
        let mut command = Command::new(program);
        command.args(soyeht_avatar::build_arguments(
            &job.data,
            &job.source,
            &job.frames,
            &job.out,
            &job.progress_file,
        ));
        // The program runs on the thread of the job, which is the one the bounded runner checks;
        // a thread beside it reads the steps.
        let stop = AtomicBool::new(false);
        let ran = thread::scope(|scope| {
            let watcher = scope.spawn(|| watch(&job.progress_file, &stop, step));
            // Raised when the run ends or unwinds, so the watcher never outlives it.
            let _raise = RaiseOnDrop(&stop);
            let ran = soyeht_process::run(command, Limits::new(self.deadline, REPORT_BYTES));
            stop.store(true, Ordering::Release);
            if watcher.join().is_err() {
                log::event("engine.avatar_build_steps_stopped", &[]);
            }
            ran
        });
        match ran {
            Ok(output) if output.success() => report_of(&output.stdout).ok_or_else(|| {
                log::event("engine.avatar_build_report_unreadable", &[]);
                avatar_build::FAILURE_BUILD_FAILED
            }),
            Ok(output) => Err(failure_kind(&output.stderr)),
            Err(soyeht_process::Error::TimedOut { .. }) => Err(avatar_build::FAILURE_TIMED_OUT),
            Err(error) => {
                log::failure("engine.avatar_build_program_failed", &error);
                Err(avatar_build::FAILURE_BUILD_FAILED)
            }
        }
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
        }
    }

    /// A folder of its own, removed when the test ends.
    fn scratch() -> crate::test_paths::Folder {
        let path =
            std::env::temp_dir().join(format!("soyeht-cli-builder-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&path).unwrap();
        crate::test_paths::Folder::new(path)
    }

    fn job(folder: &Path) -> BuildJob {
        BuildJob {
            data: folder.to_owned(),
            source: folder.join("source.png"),
            frames: folder.to_owned(),
            out: folder.join("out"),
            progress_file: folder.join("progress.json"),
        }
    }

    fn failed_with(builder: &CliBuilder, folder: &Path) -> Option<&'static str> {
        builder.build(&job(folder), &|_| ()).err()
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
                std::fs::write(go.join(format!("go{}", step.done)), b"").unwrap();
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
            deadline: DEADLINE,
        };
        assert_eq!(failed_with(&broken, &folder), Some("build_failed"));
    }
}
