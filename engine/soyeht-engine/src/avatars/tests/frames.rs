//! Making the frames of an avatar with an image provider and building the package from them
//! (contract 19 section 10), through the engine's own dispatch, with a stand-in for the programs.

use super::*;

use super::build::{Builds, StandIn};
use crate::avatar_builder::ModelState;
use std::sync::Arc;

impl Rig {
    fn generates_with(&mut self, stand_in: Arc<StandIn>) {
        self.core.hooks = Arc::new(Builds(stand_in));
    }

    /// Where the avatar keeps its package and the folders beside it.
    fn folder_of(&self, avatar: &str) -> std::path::PathBuf {
        self.directory.join("avatars").join(avatar)
    }

    fn generate(&mut self, avatar: &str) -> Result<Value> {
        self.call(
            "avatar.frames.generate",
            json!({"avatarId": avatar, "providerId": "qwen-image-2.1-comfyui",
                   "endpoint": "http://127.0.0.1:8188", "model": "qwen-image-2.1"}),
        )
    }
}

/// The folders of frames the avatar has beside its package.
fn leftovers(rig: &Rig, avatar: &str) -> Vec<String> {
    std::fs::read_dir(rig.folder_of(avatar))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.contains("building") || name.starts_with("frames"))
        .collect()
}

#[test]
fn the_frames_are_made_by_the_provider_the_person_chose_and_the_package_is_built_from_them() {
    let mut rig = Rig::new();
    let avatar = rig.avatar("Sabio").avatar_id;
    let stand_in = Arc::new(StandIn::new(None, vec![5; 10]));
    rig.generates_with(Arc::clone(&stand_in));
    let started = rig.generate(&avatar).unwrap();
    assert_eq!(started["avatar"]["build"]["state"], "building");
    // The background work ran at once: the package is built, and the frames, which are only what it
    // was built from, are gone.
    let build = rig.build_of(&avatar);
    assert_eq!(build["state"], "ready");
    assert_eq!(build["files"].as_array().unwrap().len(), 2);
    assert_eq!(
        *stand_in.framed.lock().unwrap(),
        [(
            "qwen-image-2.1-comfyui".to_owned(),
            Some("http://127.0.0.1:8188".to_owned()),
            Some("qwen-image-2.1".to_owned())
        )]
    );
    assert!(leftovers(&rig, &avatar).is_empty());
    // The address and the model are the person's to give, not required.
    rig.call(
        "avatar.frames.generate",
        json!({"avatarId": avatar, "providerId": "qwen-image-2.1-comfyui"}),
    )
    .unwrap();
    assert_eq!(stand_in.framed.lock().unwrap()[1].1, None);
}

#[test]
fn a_provider_that_fails_ends_the_build_with_its_kind_and_leaves_no_frames() {
    let mut rig = Rig::new();
    let avatar = rig.avatar("Sabio").avatar_id;
    for kind in [
        "provider_unreachable",
        "provider_key",
        "picture_size",
        "timed_out",
    ] {
        // The provider made the first picture and failed on the second: a partial run.
        let mut stand_in = StandIn::new(None, vec![5; 10]);
        stand_in.frames_fail = Some(kind);
        stand_in.frames_before_failing = 1;
        rig.generates_with(Arc::new(stand_in));
        rig.generate(&avatar).unwrap();
        rig.assert_failed(&avatar, kind);
        assert!(leftovers(&rig, &avatar).is_empty(), "{kind}");
    }
    // A word the contract does not list is the generic failure, never a message.
    let mut stand_in = StandIn::new(None, vec![5; 10]);
    stand_in.frames_fail = Some("a made up kind");
    rig.generates_with(Arc::new(stand_in));
    rig.generate(&avatar).unwrap();
    rig.assert_failed(&avatar, "build_failed");
}

#[test]
fn a_request_without_a_provider_or_for_an_avatar_that_is_not_there_is_refused_and_an_agent_cannot_ask()
 {
    let mut rig = Rig::new();
    let avatar = rig.avatar("Sabio").avatar_id;
    rig.generates_with(Arc::new(StandIn::new(None, vec![5; 10])));
    let none = rig.call("avatar.frames.generate", json!({"avatarId": avatar}));
    assert_eq!(kind(&none), ErrorKind::InvalidParams);
    let missing = rig.generate("00000000-0000-4000-8000-0000000000aa");
    assert_eq!(kind(&missing), ErrorKind::NotFound);
    for role in [Role::Agent, Role::Chief] {
        let connection = rig.connect(role, None);
        let refused = rig.call_as(
            &connection,
            "avatar.frames.generate",
            json!({"avatarId": avatar, "providerId": "qwen-image-2.1-comfyui"}),
        );
        assert_eq!(kind(&refused), ErrorKind::ForbiddenRole);
    }
    assert_eq!(rig.build_of(&avatar)["state"], "none");
}

/// A generation on a thread of its own, as the engine runs it, up to its end: what the watcher heard.
async fn generated_on_a_thread(stand_in: Arc<StandIn>) -> Vec<(String, Value)> {
    let mut rig = Rig::new();
    rig.core.background = crate::offload::Background::default();
    let avatar = rig.avatar("Sabio").avatar_id;
    let mut receiver = super::build::watching(&mut rig);
    rig.generates_with(stand_in);
    rig.generate(&avatar).unwrap();
    super::build::heard_until(&mut rig, &mut receiver, |rig, _| {
        rig.build_of(&avatar)["state"] == "ready"
    })
    .await
}

/// The pictures are announced one by one, then the build's own steps follow, then the end.
#[tokio::test]
async fn the_pictures_are_announced_one_by_one_before_the_steps_of_the_build() {
    let all = generated_on_a_thread(Arc::new(StandIn::new(None, vec![5; 10]))).await;
    let seen: Vec<(String, Value)> = all
        .into_iter()
        .filter(|(method, _)| method.starts_with("avatar."))
        .map(|(method, params)| {
            let detail = match method.as_str() {
                "avatar.build.progress" => {
                    json!([params["stage"], params["done"], params["total"]])
                }
                _ => params["avatar"]["build"]["state"].clone(),
            };
            (method, detail)
        })
        .collect();
    let progress = |stage: &str, done: u32, total: u32| {
        (
            "avatar.build.progress".to_owned(),
            json!([stage, done, total]),
        )
    };
    assert_eq!(
        seen,
        [
            ("avatar.changed".to_owned(), json!("building")),
            progress("generate", 1, 2),
            progress("generate", 2, 2),
            progress("frame", 1, 3),
            progress("frame", 2, 3),
            ("avatar.changed".to_owned(), json!("ready")),
        ]
    );
}

/// A stand-in whose next builds refuse `refusals`, one each, and that makes the frames `ids`.
fn refusing(
    ids: &[&'static str],
    refusals: &[(&'static str, Option<&'static str>)],
) -> Arc<StandIn> {
    let mut stand_in = StandIn::new(None, vec![5; 10]);
    stand_in.frame_ids = ids.to_vec();
    stand_in.refusals = std::sync::Mutex::new(refusals.iter().copied().collect());
    Arc::new(stand_in)
}

fn remade(stand_in: &StandIn) -> Vec<(String, u32)> {
    stand_in.remade.lock().unwrap().clone()
}

#[test]
fn a_frame_the_build_refuses_is_made_again_and_the_build_goes_on_until_the_bounds() {
    let mut rig = Rig::new();
    let avatar = rig.avatar("Sabio").avatar_id;
    // Refused once, then accepted: the second picture of the frame is the one built.
    let once = refusing(&["A", "blink"], &[("lips_outside", Some("A"))]);
    rig.generates_with(Arc::clone(&once));
    rig.generate(&avatar).unwrap();
    assert_eq!(rig.build_of(&avatar)["state"], "ready");
    assert_eq!(remade(&once), [("A".to_owned(), 2)]);
    assert!(leftovers(&rig, &avatar).is_empty());
    // Refused three times: the third picture was the last, and the build fails with its kind.
    let thrice = refusing(&["A", "blink"], &[("lips_outside", Some("A")); 3]);
    rig.generates_with(Arc::clone(&thrice));
    rig.generate(&avatar).unwrap();
    rig.assert_failed(&avatar, "lips_outside");
    assert_eq!(remade(&thrice), [("A".to_owned(), 2), ("A".to_owned(), 3)]);
    assert!(leftovers(&rig, &avatar).is_empty());
    // Each frame has its own attempts, and the job has six remakes in all.
    let ids = ["a", "b", "c", "d", "e", "f", "g"];
    let every = refusing(&ids, &ids.map(|id| ("no_face", Some(id))));
    rig.generates_with(Arc::clone(&every));
    rig.generate(&avatar).unwrap();
    rig.assert_failed(&avatar, "no_face");
    assert_eq!(remade(&every).len(), 6);
    assert_eq!(remade(&every)[5], ("f".to_owned(), 2));
}

#[test]
fn only_a_frame_this_job_made_and_a_new_picture_can_fix_is_made_again() {
    let mut rig = Rig::new();
    let avatar = rig.avatar("Sabio").avatar_id;
    for (kind, frame) in [
        // About the face or the picture, not about one frame.
        ("face_too_small", None),
        ("no_face", None),
        // A kind a new picture does not fix, though it names a frame.
        ("package", Some("A")),
        ("missing_frame", Some("A")),
        // A frame this job did not make.
        ("lips_outside", Some("zzz")),
    ] {
        let stand_in = refusing(&["A", "blink"], &[(kind, frame)]);
        rig.generates_with(Arc::clone(&stand_in));
        rig.generate(&avatar).unwrap();
        rig.assert_failed(&avatar, kind);
        assert!(remade(&stand_in).is_empty(), "{kind} {frame:?}");
    }
}

/// The remake is a step the person sees, between the pictures made and the steps of the build that
/// goes on.
#[tokio::test]
async fn a_remake_is_announced_as_a_step_of_its_frame_and_its_attempt() {
    let refused = refusing(&["A", "blink"], &[("lips_outside", Some("A"))]);
    let all = generated_on_a_thread(refused).await;
    let steps: Vec<Value> = all
        .into_iter()
        .filter(|(method, _)| method == "avatar.build.progress")
        .map(|(_, params)| json!([params["stage"], params["done"], params["total"]]))
        .collect();
    assert_eq!(
        steps,
        [
            json!(["generate", 1, 2]),
            json!(["generate", 2, 2]),
            json!(["frame", 1, 3]),
            json!(["frame", 2, 3]),
            json!(["remake:A", 2, 3]),
            json!(["frame", 1, 3]),
            json!(["frame", 2, 3]),
        ]
    );
}

#[test]
fn the_frames_are_removed_when_the_build_fails_after_they_were_made() {
    let mut rig = Rig::new();
    let avatar = rig.avatar("Sabio").avatar_id;
    // The build refuses with a kind a new picture does not fix: the frames made are not kept.
    rig.generates_with(Arc::new(StandIn::new(Some("package"), vec![5; 10])));
    rig.generate(&avatar).unwrap();
    rig.assert_failed(&avatar, "package");
    assert!(leftovers(&rig, &avatar).is_empty());
}

#[test]
fn a_folder_of_frames_an_earlier_run_left_is_swept_when_the_next_one_starts() {
    let mut rig = Rig::new();
    let avatar = rig.avatar("Sabio").avatar_id;
    let folder = rig.folder_of(&avatar);
    for name in ["frames.building-one", ".frames.building-two"] {
        std::fs::create_dir_all(folder.join(name)).unwrap();
        std::fs::write(folder.join(name).join("A.png"), b"left").unwrap();
    }
    assert_eq!(leftovers(&rig, &avatar).len(), 2);
    rig.generates_with(Arc::new(StandIn::new(None, vec![5; 10])));
    rig.generate(&avatar).unwrap();
    assert_eq!(rig.build_of(&avatar)["state"], "ready");
    assert!(leftovers(&rig, &avatar).is_empty());
}

fn missing(id: &str, reason: Option<&str>) -> ModelState {
    ModelState {
        id: id.to_owned(),
        bytes: Some(1),
        installed: false,
        reason: reason.map(str::to_owned),
    }
}

/// The build is checked before it starts: a computer that cannot build refuses the call at once,
/// leaves any earlier package ready and readable, and never asks the provider.
#[test]
fn a_build_that_cannot_run_here_fails_before_the_first_picture() {
    let mut rig = Rig::new();
    let avatar = rig.avatar("Sabio").avatar_id;
    // The avatar has a package from an earlier build, which a refused pre-check leaves alone.
    rig.generates_with(Arc::new(StandIn::new(None, vec![5; 10])));
    rig.generate(&avatar).unwrap();
    let before = rig.build_of(&avatar);
    let hash = before["packageHash"].as_str().unwrap().to_owned();
    let events_before = rig.changes().len();
    let package = rig.folder_of(&avatar).join("package");
    assert!(package.is_dir());
    for (models, expected) in [
        (
            Ok(vec![missing("face-detector", None)]),
            ErrorKind::TransitionRefused,
        ),
        (
            Ok(vec![missing("onnxruntime", Some("unsupported"))]),
            ErrorKind::PlatformUnsupported,
        ),
        (Err("build_program_missing"), ErrorKind::InternalError),
    ] {
        let mut stand_in = StandIn::new(None, vec![5; 10]);
        stand_in.models = models;
        let stand_in = Arc::new(stand_in);
        rig.generates_with(Arc::clone(&stand_in));
        assert_eq!(kind(&rig.generate(&avatar)), expected);
        assert_eq!(rig.build_of(&avatar), before);
        assert_eq!(rig.changes().len(), events_before);
        assert!(stand_in.framed.lock().unwrap().is_empty());
        assert!(leftovers(&rig, &avatar).is_empty());
        assert!(package.is_dir());
        assert!(rig.read(&avatar, &hash, "avatar.json", 0, 64).is_ok());
    }
}

/// A job whose time is over makes no more pictures and builds nothing.
#[test]
fn a_job_whose_time_is_over_runs_nothing_more() {
    let folder = crate::test_paths::scratch_folder("job-time");
    std::fs::write(folder.join("source.png"), png(1)).unwrap();
    let stand_in = StandIn::new(Some("package"), vec![5; 10]);
    let (job, frames) = (
        crate::avatar_builder::BuildJob {
            data: folder.to_path_buf(),
            source: folder.join("source.png"),
            frames: folder.join("frames"),
            out: folder.join("out"),
            progress_file: folder.join("progress.json"),
            ends_at: std::time::Instant::now(),
        },
        crate::avatar_builder::FramesJob {
            seed_key: "key".into(),
            data: folder.to_path_buf(),
            source: folder.join("source.png"),
            out: folder.join("frames"),
            provider: "qwen-image-2.1-comfyui".into(),
            endpoint: None,
            model: None,
            ends_at: std::time::Instant::now(),
            takes_seed: Default::default(),
        },
    );
    let made = super::super::build::retry::produce(&stand_in, &job, Some(&frames), &|_| (), &|| ());
    // The build would have failed with `package`, and the provider would have been asked.
    assert_eq!(made.err(), Some("timed_out"));
    assert!(stand_in.framed.lock().unwrap().is_empty());
}
