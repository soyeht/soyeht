//! Making the frames of an avatar with `soyeht avatar frame` (ADR 0166 slices 9a and 9b, contract 19
//! section 10): one edit of the avatar's source picture for each frame of the package, by the image
//! provider the person chose. The program is the `soyeht` command line that ships next to the engine,
//! which talks to the provider (a local ComfyUI, or a cloud service with the key kept on this
//! computer) through the bounded runner; the engine only orders the edits and counts them.

use super::{
    cli::{CliBuilder, program, run_program, within},
    retry,
};
use crate::{
    avatar_builder::{Framed, FramesJob, Installed, Step},
    immutable_file::hex_digest,
};
use serde_json::Value;
use soyeht_platform::log;
use soyeht_process::Limits;
use soyeht_protocol::limits;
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

/// Whether `id` is safe to name a file in the frames folder: the program's word is joined into a
/// path, so it holds nothing but letters, digits, `_` and `-`.
fn plain_id(id: &str) -> bool {
    // A remake names its stage `remake:<id>`, which a progress event holds to `avatarBuildStageChars`.
    !id.is_empty()
        && id.len() <= limits::AVATAR_BUILD_STAGE_CHARS - retry::REMAKE_STAGE.len()
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// The ids of the frames the package reads, from `soyeht avatar frames`, in its order; a list with an
/// id that is not plain, or more frames than `FRAMES_CEILING`, is not the frames.
fn frame_ids(stdout: &[u8]) -> Option<Vec<String>> {
    let value: Value = serde_json::from_slice(stdout).ok()?;
    let ids: Vec<String> = value["frames"]
        .as_array()?
        .iter()
        .filter(|frame| frame["group"] != NOT_READ_GROUP)
        .map(|frame| {
            frame["id"]
                .as_str()
                .filter(|id| plain_id(id))
                .map(str::to_owned)
        })
        .collect::<Option<_>>()?;
    (!ids.is_empty() && ids.len() <= retry::FRAMES_CEILING).then_some(ids)
}

/// Whether the provider takes a seed, from `soyeht avatar providers`: a provider that does not
/// refuses one, so none is given to it. One the catalogue does not list takes none, and the first
/// edit says it is unknown.
fn takes_seed(stdout: &[u8], provider: &str) -> Option<bool> {
    let value: Value = serde_json::from_slice(stdout).ok()?;
    let listed = value["providers"].as_array()?;
    Some(
        listed
            .iter()
            .find(|entry| entry["id"] == provider)
            .is_some_and(|entry| entry["takesSeed"] == true),
    )
}

/// The seed of one attempt at one frame: made from the request's key, the frame and the attempt, so
/// that a rerun of the request makes the same pictures and another attempt makes another.
pub(super) fn seed_of(key: &str, frame: &str, attempt: u32) -> u64 {
    let digest = hex_digest(format!("{key}\n{frame}\n{attempt}").as_bytes());
    // Four bytes: a seed every provider accepts.
    u64::from_str_radix(&digest[..8], 16).unwrap_or(1)
}

impl CliBuilder {
    fn frame_program(&self) -> std::result::Result<PathBuf, &'static str> {
        self.frames_program
            .clone()
            .or_else(|| program("soyeht"))
            .ok_or("build_program_missing")
    }

    /// `soyeht --data-dir DIR avatar WORDS`, which runs for `deadline` (less when the job's own time
    /// is nearly over) and says what `read` makes of it.
    fn ask<T>(
        &self,
        job: &FramesJob,
        words: &[&str],
        deadline: Duration,
        read: impl FnOnce(&[u8]) -> Option<T>,
    ) -> std::result::Result<T, &'static str> {
        let limits = Limits::new(within(deadline, job.ends_at)?, OUTPUT_BYTES);
        let mut command = Command::new(self.frame_program()?);
        command.arg("--data-dir").arg(&job.data).arg("avatar");
        command.args(words);
        run_program(command, limits, None, "frames", read).map_err(|error| error.kind)
    }

    /// One edit of the source picture for `frame`, written to `<out>/<frame>.png`, with the seed
    /// that `attempt` gets when the provider takes one.
    fn edit(&self, job: &FramesJob, frame: &str, attempt: u32) -> Installed {
        let seeded = match job.takes_seed.get() {
            Some(seeded) => *seeded,
            None => {
                let read = self.ask(job, &["providers"], LIST_DEADLINE, |stdout| {
                    takes_seed(stdout, &job.provider)
                })?;
                *job.takes_seed.get_or_init(|| read)
            }
        };
        let (source, out) = (
            job.source.to_string_lossy(),
            job.out.join(format!("{frame}.png")),
        );
        let out = out.to_string_lossy();
        let seed = seed_of(&job.seed_key, frame, attempt).to_string();
        let mut words = vec![
            "frame",
            "--provider",
            &job.provider,
            "--frame",
            frame,
            "--source",
            &source,
            "--out",
            &out,
        ];
        for (flag, value) in [("--endpoint", &job.endpoint), ("--model", &job.model)] {
            if let Some(value) = value {
                words.extend([flag, value]);
            }
        }
        if seeded {
            words.extend(["--seed", &seed]);
        }
        self.ask(job, &words, self.frame_deadline, |_| Some(()))
    }

    /// Makes every frame into `job.out`, calling `step` after each; the first that fails ends it with
    /// its stable kind (`soyeht_image::Error::kind`, which the program prints on standard error).
    pub(super) fn frames(&self, job: &FramesJob, step: &(dyn Fn(Step) + Sync)) -> Framed {
        let ids = self.ask(job, &["frames"], LIST_DEADLINE, frame_ids)?;
        // The folder is the engine's own, in the avatar's folder.
        if let Err(error) = std::fs::create_dir_all(&job.out) {
            log::failure("engine.avatar_frames_folder_failed", &error);
            return Err("io");
        }
        let total = u32::try_from(ids.len()).unwrap_or(u32::MAX);
        for (index, id) in ids.iter().enumerate() {
            self.edit(job, id, 1)?;
            step(Step {
                stage: "generate".to_owned(),
                done: u32::try_from(index + 1).unwrap_or(u32::MAX),
                total,
            });
        }
        Ok(ids)
    }

    /// The picture of `frame` made again for attempt `attempt`, over the one the build refused.
    pub(super) fn remake(&self, job: &FramesJob, frame: &str, attempt: u32) -> Installed {
        self.edit(job, frame, attempt)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::avatar_builder::AvatarBuilder;
    use std::{os::unix::fs::PermissionsExt, path::Path, sync::Mutex, time::Instant};

    /// A program that plays `soyeht --data-dir DIR avatar ...`: `frames` lists three frames, the
    /// third a resting mouth, and `frame` writes the file named by `--out` (`${12}`) and records its
    /// arguments, unless `body` says otherwise.
    fn program(folder: &Path, body: &str) -> CliBuilder {
        program_with_seed(folder, body, true)
    }

    /// As `program`, the catalogue saying whether the provider takes a seed.
    fn program_with_seed(folder: &Path, body: &str, takes_seed: bool) -> CliBuilder {
        let path = folder.join("soyeht-stand-in");
        let providers = format!(
            r#"echo '{{"providers":[{{"id":"other","takesSeed":true}},{{"id":"qwen-image-2.1-comfyui","takesSeed":{takes_seed}}}]}}'"#
        );
        let listing = r#"echo '{"frames":[{"id":"A","group":"mouth"},{"id":"blink","group":"blink"},{"id":"smile","group":"resting"}]}'"#;
        let script = format!(
            "#!/bin/sh\nif [ \"$4\" = frames ]; then {listing}; exit 0; fi\n\
             if [ \"$4\" = providers ]; then echo read >> \"$0.providers\"; {providers}; exit 0; fi\n{body}"
        );
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut builder = CliBuilder::default();
        builder.frames_program = Some(path);
        builder.frame_deadline = Duration::from_secs(60);
        builder
    }

    fn job(folder: &Path) -> FramesJob {
        FramesJob {
            seed_key: "key-1".into(),
            data: folder.to_owned(),
            source: folder.join("source.png"),
            out: folder.join("frames"),
            provider: "qwen-image-2.1-comfyui".into(),
            endpoint: Some("http://127.0.0.1:8188".into()),
            model: None,
            ends_at: Instant::now() + Duration::from_secs(600),
            takes_seed: Default::default(),
        }
    }

    fn scratch() -> crate::test_paths::Folder {
        crate::test_paths::scratch_folder("frames")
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
        assert_eq!(made, Ok(vec!["A".to_owned(), "blink".to_owned()]));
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
        // The seed of each picture is made from the key, the frame and the attempt.
        let seed = |frame: &str, attempt| seed_of("key-1", frame, attempt);
        assert!(
            first.ends_with(&format!("--seed {}", seed("A", 1))),
            "{first}"
        );
        let second = calls.lines().nth(1).unwrap();
        assert!(
            second.contains("--frame blink")
                && second.ends_with(&format!("--seed {}", seed("blink", 1)))
        );
    }

    #[test]
    fn a_picture_is_made_again_with_the_seed_of_its_attempt_and_a_provider_without_seeds_is_given_none()
     {
        let folder = scratch();
        let log = folder.join("calls.txt");
        let body = format!(
            "echo \"$@\" >> '{}'\necho made > \"${{12}}\"\n",
            log.display()
        );
        std::fs::create_dir_all(folder.join("frames")).unwrap();
        let builder = program(&folder, &body);
        builder.remake_frame(&job(&folder), "A", 2).unwrap();
        builder.remake_frame(&job(&folder), "A", 3).unwrap();
        builder.remake_frame(&job(&folder), "A", 2).unwrap();
        let calls = std::fs::read_to_string(&log).unwrap();
        let seeds: Vec<&str> = calls
            .lines()
            .map(|line| line.rsplit(' ').next().unwrap())
            .collect();
        assert_eq!(seeds[0], seed_of("key-1", "A", 2).to_string());
        assert_ne!(seeds[0], seeds[1], "another attempt, another picture");
        assert_eq!(
            seeds[0], seeds[2],
            "the same attempt of a rerun, the same picture"
        );
        assert_ne!(seed_of("key-1", "A", 2), seed_of("key-2", "A", 2));
        assert_ne!(seed_of("key-1", "A", 2), seed_of("key-1", "E", 2));
        assert!(seed_of("key-1", "A", 2) <= u64::from(u32::MAX));
        // A provider that takes no seed refuses one, so none is given.
        let plain = program_with_seed(&folder, &body, false);
        std::fs::remove_file(&log).unwrap();
        plain.remake_frame(&job(&folder), "A", 2).unwrap();
        assert!(!std::fs::read_to_string(&log).unwrap().contains("--seed"));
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
    #[test]
    fn an_id_that_is_not_plain_is_not_joined_into_a_path() {
        let list =
            |id: &str| format!(r#"{{"frames":[{{"id":"{id}","group":"mouth"}}]}}"#).into_bytes();
        assert_eq!(frame_ids(&list("A")), Some(vec!["A".to_owned()]));
        assert_eq!(
            frame_ids(&list("mouth_wide-2")).map(|ids| ids.len()),
            Some(1)
        );
        for odd in ["../A", "a/b", "", "A.png", "A B", "\\A", "/etc/passwd"] {
            assert_eq!(frame_ids(&list(odd)), None, "{odd:?}");
        }
        // `remake:<id>` is a stage of a progress event, which holds to `avatarBuildStageChars`.
        let longest = "f".repeat(limits::AVATAR_BUILD_STAGE_CHARS - retry::REMAKE_STAGE.len());
        assert_eq!(frame_ids(&list(&longest)).map(|ids| ids.len()), Some(1));
        assert_eq!(frame_ids(&list(&format!("{longest}f"))), None);
        // A list longer than the job's deadline was made for is not the frames.
        let many = |count: usize| {
            let frames: Vec<String> = (0..count)
                .map(|n| format!(r#"{{"id":"f{n}","group":"mouth"}}"#))
                .collect();
            format!(r#"{{"frames":[{}]}}"#, frames.join(",")).into_bytes()
        };
        assert!(frame_ids(&many(retry::FRAMES_CEILING)).is_some());
        assert!(frame_ids(&many(retry::FRAMES_CEILING + 1)).is_none());
    }

    #[test]
    fn the_whole_job_has_the_time_of_the_real_frames_at_the_slowest_provider() {
        let frames = soyeht_image::spec().unwrap().frames.len();
        assert!(frames <= retry::FRAMES_CEILING, "{frames} frames");
        let slowest = soyeht_image::registry()
            .unwrap()
            .iter()
            .map(|provider| provider.timeout_seconds)
            .max()
            .unwrap();
        assert!(Duration::from_secs(slowest) <= FRAME_DEADLINE);
        let wanted = (frames as u32 + retry::MAX_REMAKES) * Duration::from_secs(slowest);
        assert!(retry::JOB_DEADLINE >= wanted + super::super::cli::BUILD_DEADLINE);
    }

    #[test]
    fn the_providers_are_read_once_for_a_job_not_before_every_picture() {
        let folder = scratch();
        let builder = program(&folder, "echo made > \"${12}\"\necho '{\"frame\":\"x\"}'\n");
        let job = job(&folder);
        builder.make_frames(&job, &|_| ()).unwrap();
        builder.remake_frame(&job, "A", 2).unwrap();
        let reads = std::fs::read_to_string(folder.join("soyeht-stand-in.providers")).unwrap();
        assert_eq!(reads.lines().count(), 1);
    }

    #[test]
    fn a_program_runs_no_longer_than_the_time_the_job_has_left() {
        let folder = scratch();
        let log = folder.join("calls.txt");
        let body = format!("echo \"$@\" >> '{}'\nsleep 30\n", log.display());
        let builder = program(&folder, &body);
        // Nothing is left: nothing is run.
        let mut over = job(&folder);
        over.ends_at = Instant::now();
        assert_eq!(builder.make_frames(&over, &|_| ()), Err("timed_out"));
        assert!(!log.exists(), "the program was started");
        // A little is left, and the program would take longer: it is ended there, though its own
        // deadline is a minute and the listing's too.
        let mut short = job(&folder);
        short.ends_at = Instant::now() + Duration::from_secs(1);
        let began = Instant::now();
        assert_eq!(builder.make_frames(&short, &|_| ()), Err("timed_out"));
        assert!(began.elapsed() < Duration::from_secs(20));
    }

    #[test]
    fn every_kind_the_frame_program_says_is_one_the_contract_lists_for_a_failed_build() {
        for kind in &soyeht_image::KINDS {
            assert!(
                soyeht_protocol::avatar_build::FAILURES.contains(kind),
                "{kind}"
            );
        }
    }
}
