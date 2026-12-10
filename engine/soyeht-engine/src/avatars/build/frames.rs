//! Making the frames of an avatar with `soyeht avatar frame` (ADR 0166 slices 9a and 9b, contract 19
//! section 10): one edit of the avatar's source picture for each frame of the package, by the image
//! provider the person chose. The program is the `soyeht` command line that ships next to the engine,
//! which talks to the provider (a local ComfyUI, or a cloud service with the key kept on this
//! computer) through the bounded runner; the engine only orders the edits and counts them.

use super::cli::{CliBuilder, run_program};
use crate::{
    agents::mcp::sibling_executable,
    avatar_builder::{FramesJob, Installed, Step},
};
use serde_json::Value;
use soyeht_platform::log;
use soyeht_process::Limits;
use std::{path::PathBuf, process::Command, time::Duration};

/// How long one edit may take: the slowest provider of the catalogue takes fifteen minutes.
pub(super) const FRAME_DEADLINE: Duration = Duration::from_secs(1200);
/// How long the list of the frames may take to read.
const LIST_DEADLINE: Duration = Duration::from_secs(60);
/// What the program may print: the list of the frames, or the answer to one edit.
const OUTPUT_BYTES: usize = 256 * 1024;
/// The group of the frames the package does not read: the two resting mouths are parameters of the
/// continuous mouth (`docs/avatar-build.md`).
const NOT_READ_GROUP: &str = "resting";

/// The ids of the frames the package reads, from `soyeht avatar frames`, in its order.
fn frame_ids(stdout: &[u8]) -> Option<Vec<String>> {
    let value: Value = serde_json::from_slice(stdout).ok()?;
    let ids: Vec<String> = value["frames"]
        .as_array()?
        .iter()
        .filter(|frame| frame["group"] != NOT_READ_GROUP)
        .map(|frame| frame["id"].as_str().map(str::to_owned))
        .collect::<Option<_>>()?;
    (!ids.is_empty()).then_some(ids)
}

/// The `soyeht` program: next to the engine.
fn program() -> Option<PathBuf> {
    match sibling_executable("soyeht") {
        Ok(path) if path.is_file() => Some(path),
        Ok(_) => None,
        Err(error) => {
            log::failure("engine.avatar_frame_program_unknown", &error);
            None
        }
    }
}

impl CliBuilder {
    /// Makes every frame into `job.out`, calling `step` after each; the first that fails ends it with
    /// its stable kind (`soyeht_image::Error::kind`, which the program prints on standard error).
    pub(super) fn frames(&self, job: &FramesJob, step: &(dyn Fn(Step) + Sync)) -> Installed {
        let program = self
            .frames_program
            .clone()
            .or_else(program)
            .ok_or("build_program_missing")?;
        let command = |words: &[&str]| {
            let mut command = Command::new(&program);
            command.arg("--data-dir").arg(&job.data).arg("avatar");
            command.args(words);
            command
        };
        let ids = run_program(
            command(&["frames"]),
            Limits::new(LIST_DEADLINE, OUTPUT_BYTES),
            None,
            "frames",
            frame_ids,
        )?;
        // The folder is the engine's own, in the avatar's folder.
        if let Err(error) = std::fs::create_dir_all(&job.out) {
            log::failure("engine.avatar_frames_folder_failed", &error);
            return Err("io");
        }
        let total = u32::try_from(ids.len()).unwrap_or(u32::MAX);
        for (index, id) in ids.iter().enumerate() {
            let mut edit = command(&["frame", "--provider", &job.provider, "--frame", id]);
            edit.arg("--source")
                .arg(&job.source)
                .arg("--out")
                .arg(job.out.join(format!("{id}.png")));
            for (flag, value) in [("--endpoint", &job.endpoint), ("--model", &job.model)] {
                if let Some(value) = value {
                    edit.arg(flag).arg(value);
                }
            }
            let limits = Limits::new(self.frame_deadline, OUTPUT_BYTES);
            run_program(edit, limits, None, "frame", |_| Some(()))?;
            step(Step {
                stage: "generate".to_owned(),
                done: u32::try_from(index + 1).unwrap_or(u32::MAX),
                total,
            });
        }
        Ok(())
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::avatar_builder::AvatarBuilder;
    use std::{os::unix::fs::PermissionsExt, path::Path, sync::Mutex};

    /// A program that plays `soyeht --data-dir DIR avatar ...`: `frames` lists three frames, the
    /// third a resting mouth, and `frame` writes the file named by `--out` (`${12}`) and records its
    /// arguments, unless `body` says otherwise.
    fn program(folder: &Path, body: &str) -> CliBuilder {
        let path = folder.join("soyeht-stand-in");
        let listing = r#"echo '{"frames":[{"id":"A","group":"mouth"},{"id":"blink","group":"blink"},{"id":"smile","group":"resting"}]}'"#;
        let script =
            format!("#!/bin/sh\nif [ \"$4\" = frames ]; then {listing}; exit 0; fi\n{body}");
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut builder = CliBuilder::default();
        builder.frames_program = Some(path);
        builder.frame_deadline = Duration::from_secs(60);
        builder
    }

    fn job(folder: &Path) -> FramesJob {
        FramesJob {
            data: folder.to_owned(),
            source: folder.join("source.png"),
            out: folder.join("frames"),
            provider: "qwen-image-2.1-comfyui".into(),
            endpoint: Some("http://127.0.0.1:8188".into()),
            model: None,
        }
    }

    fn scratch() -> crate::test_paths::Folder {
        let path = std::env::temp_dir().join(format!("soyeht-frames-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&path).unwrap();
        crate::test_paths::Folder::new(path)
    }

    #[test]
    fn the_frames_of_the_package_are_made_one_by_one_with_what_the_person_gave() {
        let folder = scratch();
        let log = folder.join("calls.txt");
        let body = format!(
            "echo \"$@\" >> '{}'\necho made > \"${{12}}\"\necho '{{\"frame\":\"x\"}}'\n",
            log.display()
        );
        let builder = program(&folder, &body);
        let seen = Mutex::new(Vec::new());
        let made = builder.make_frames(&job(&folder), &|step| {
            seen.lock()
                .unwrap()
                .push((step.stage, step.done, step.total));
        });
        assert_eq!(made, Ok(()));
        // The resting mouth is not read by the package, so it is not made.
        assert_eq!(
            *seen.lock().unwrap(),
            [("generate".to_owned(), 1, 2), ("generate".to_owned(), 2, 2)]
        );
        let out = folder.join("frames");
        assert!(out.join("A.png").is_file() && out.join("blink.png").is_file());
        assert!(!out.join("smile.png").exists());
        let calls = std::fs::read_to_string(&log).unwrap();
        let first = calls.lines().next().unwrap();
        assert!(first.contains("avatar frame --provider qwen-image-2.1-comfyui --frame A"));
        assert!(first.contains("--endpoint http://127.0.0.1:8188"));
        assert!(!first.contains("--model"), "no model was given");
    }

    #[test]
    fn a_provider_that_fails_gives_its_kind_after_the_pictures_that_were_made() {
        let folder = scratch();
        let failing = "if [ \"$8\" = blink ]; then \
            echo '{\"error\":\"no\",\"kind\":\"provider_unreachable\"}' >&2; exit 1; fi\n\
            echo made > \"${12}\"\n";
        let seen = Mutex::new(Vec::new());
        let made = program(&folder, failing).make_frames(&job(&folder), &|step| {
            seen.lock().unwrap().push(step.done);
        });
        assert_eq!(made, Err("provider_unreachable"));
        assert_eq!(*seen.lock().unwrap(), [1]);
        // A word that is not a kind is the generic failure; one that runs too long is `timed_out`.
        let odd = "echo '{\"error\":\"no\",\"kind\":\"something\"}' >&2\nexit 1\n";
        let made = program(&folder, odd).make_frames(&job(&folder), &|_| ());
        assert_eq!(made, Err("build_failed"));
        let mut slow = program(&folder, "sleep 30\n");
        slow.frame_deadline = Duration::from_secs(1);
        assert_eq!(slow.make_frames(&job(&folder), &|_| ()), Err("timed_out"));
        // A list that is not the frames, and a program that is not there.
        let bad = folder.join("bad");
        std::fs::write(&bad, "#!/bin/sh\necho nonsense\n").unwrap();
        std::fs::set_permissions(&bad, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut broken = CliBuilder::default();
        broken.frames_program = Some(bad);
        assert_eq!(
            broken.make_frames(&job(&folder), &|_| ()),
            Err("build_failed")
        );
        assert_eq!(
            CliBuilder::default().make_frames(&job(&folder), &|_| ()),
            Err("build_program_missing")
        );
    }
}
