//! The program that builds: the `soyeht` command line the engine ships next to itself.

use super::kind_named;
use crate::avatar_builder::{AvatarBuilder, BuildJob, BuildReport, Step};
use serde_json::Value;
use soyeht_platform::log;
use soyeht_process::Limits;
use soyeht_protocol::AvatarPackageFile;
use std::{fs, path::PathBuf, process::Command, thread, time::Duration};

/// How long a build may run before it is ended; it takes seconds, so this is a stuck one.
const DEADLINE: Duration = Duration::from_secs(600);
/// How often the progress file is read while the program runs.
const POLL: Duration = Duration::from_millis(250);
/// What the program may print on standard output: its report.
const REPORT_BYTES: usize = 256 * 1024;
/// The longest stage name taken from the program.
const STAGE_CHARS: usize = 32;

/// Builds with `soyeht`; `program` is where it is when it is not next to the engine (a test).
#[derive(Default)]
pub(crate) struct CliBuilder {
    program: Option<PathBuf>,
}

/// The program's file: `soyeht` in the folder of the engine's own executable.
fn program() -> Option<PathBuf> {
    let name = if cfg!(windows) {
        "soyeht.exe"
    } else {
        "soyeht"
    };
    let Ok(engine) = std::env::current_exe() else {
        return None;
    };
    let path = engine.parent()?.join(name);
    path.is_file().then_some(path)
}

/// The step the progress file holds, when it holds one: the program writes it whole, in one rename.
fn step_of(file: &std::path::Path) -> Option<Step> {
    let Ok(bytes) = fs::read(file) else {
        return None;
    };
    let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
        return None;
    };
    let stage = value["stage"].as_str()?;
    let (done, total) = (value["done"].as_u64()?, value["total"].as_u64()?);
    (stage.chars().count() <= STAGE_CHARS && total >= 1).then(|| Step {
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
        .unwrap_or("build_failed")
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

impl AvatarBuilder for CliBuilder {
    fn build(
        &self,
        job: &BuildJob,
        step: &mut dyn FnMut(Step),
    ) -> Result<BuildReport, &'static str> {
        let program = self
            .program
            .clone()
            .or_else(program)
            .ok_or("build_program_missing")?;
        let mut command = Command::new(program);
        command
            .arg("--data-dir")
            .arg(&job.data)
            .args(["avatar", "build", "--source"])
            .arg(&job.source)
            .arg("--frames")
            .arg(&job.frames)
            .arg("--out")
            .arg(&job.out)
            .arg("--progress-file")
            .arg(&job.progress_file);
        let ran = thread::scope(|scope| {
            let running = scope
                .spawn(move || soyeht_process::run(command, Limits::new(DEADLINE, REPORT_BYTES)));
            let mut last: Option<(String, u32)> = None;
            let mut poll = |step: &mut dyn FnMut(Step)| {
                if let Some(now) = step_of(&job.progress_file)
                    && last.as_ref() != Some(&(now.stage.clone(), now.done))
                {
                    last = Some((now.stage.clone(), now.done));
                    step(now);
                }
            };
            while !running.is_finished() {
                poll(step);
                thread::sleep(POLL);
            }
            poll(step);
            running.join()
        });
        match ran {
            Ok(Ok(output)) if output.success() => report_of(&output.stdout).ok_or("build_failed"),
            Ok(Ok(output)) => Err(failure_kind(&output.stderr)),
            Ok(Err(soyeht_process::Error::TimedOut { .. })) => Err("timed_out"),
            Ok(Err(error)) => {
                log::failure("engine.avatar_build_program_failed", &error);
                Err("build_failed")
            }
            Err(panicked) => {
                drop(panicked);
                Err("build_failed")
            }
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::immutable_file::hex_digest;
    use std::os::unix::fs::PermissionsExt;

    /// A program that plays `soyeht avatar build`: it writes two steps to the progress file a
    /// moment apart, makes a one-file package and reports it, or fails with `kind`.
    fn program(folder: &std::path::Path, fails: Option<&str>) -> PathBuf {
        let body = match fails {
            Some(kind) => format!(
                "echo 'noise' >&2\necho '{{\"error\":\"a message\",\"kind\":\"{kind}\"}}' >&2\nexit 1\n"
            ),
            None => format!(
                "printf '{{\"stage\":\"frame\",\"done\":1,\"total\":3}}' > \"${{12}}\"\nsleep 0.7\n\
                 printf '{{\"stage\":\"mesh\",\"done\":2,\"total\":3}}' > \"${{12}}\"\nsleep 0.7\n\
                 mkdir -p \"${{10}}\"\nprintf '{{}}' > \"${{10}}/avatar.json\"\n\
                 echo '{{\"hash\":\"{h}\",\"files\":[{{\"path\":\"avatar.json\",\"bytes\":2,\"sha256\":\"{s}\"}}]}}'\n",
                h = "a".repeat(64),
                s = hex_digest(b"{}"),
            ),
        };
        let path = folder.join("soyeht-stand-in");
        std::fs::write(&path, format!("#!/bin/sh\n{body}")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    /// A folder of its own, removed when the test ends.
    fn scratch() -> crate::test_paths::Folder {
        let path =
            std::env::temp_dir().join(format!("soyeht-cli-builder-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&path).unwrap();
        crate::test_paths::Folder::new(path)
    }

    fn job(folder: &std::path::Path) -> BuildJob {
        BuildJob {
            data: folder.to_owned(),
            source: folder.join("source.png"),
            frames: folder.to_owned(),
            out: folder.join("out"),
            progress_file: folder.join("progress.json"),
        }
    }

    #[test]
    fn the_steps_in_the_progress_file_are_seen_while_the_program_runs_and_its_report_is_read() {
        let folder = scratch();
        let builder = CliBuilder {
            program: Some(program(&folder, None)),
        };
        let mut seen = Vec::new();
        let report = builder
            .build(&job(&folder), &mut |step| {
                seen.push((step.stage, step.done))
            })
            .unwrap();
        assert_eq!(report.hash, "a".repeat(64));
        assert_eq!(report.files.len(), 1);
        assert_eq!(report.files[0].sha256, hex_digest(b"{}"));
        assert_eq!(
            seen,
            [("frame".to_owned(), 1), ("mesh".to_owned(), 2)],
            "each step once, in order"
        );
    }

    #[test]
    fn a_program_that_fails_gives_the_kind_in_its_last_line_of_errors_and_one_that_is_missing_is_named()
     {
        let folder = scratch();
        for (kind, named) in [("no_face", "no_face"), ("a made up kind", "build_failed")] {
            let builder = CliBuilder {
                program: Some(program(&folder, Some(kind))),
            };
            let failed = builder.build(&job(&folder), &mut |_| ());
            assert_eq!(failed.err(), Some(named));
        }
        let missing = CliBuilder {
            program: Some(folder.join("not-there")),
        };
        assert_eq!(
            missing.build(&job(&folder), &mut |_| ()).err(),
            Some("build_failed")
        );
    }
}
