//! The build of an avatar's package and its read, through the engine's own dispatch (contract 19
//! section 7), with a stand-in for the program that builds.

use super::*;

use crate::avatar_builder::{
    AvatarBuilder, BuildError, BuildJob, BuildReport, Built, Framed, FramesJob, Installed,
    ModelState, Step,
};
use soyeht_protocol::AvatarPackageFile;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
    mpsc,
};

/// What a program that builds can get wrong in the report it gives the engine.
#[derive(Clone, Copy)]
enum Defect {
    WrongSha,
    WrongSize,
    OutOfTheFolder,
    Absolute,
    NoDocument,
    TooManyFiles,
    WrongHash,
}

/// Holds a stand-in program until the test sends on the gate.
pub(super) fn wait_at(gate: &Mutex<mpsc::Receiver<()>>) {
    gate.lock()
        .unwrap()
        .recv_timeout(std::time::Duration::from_secs(30))
        .unwrap();
}

/// Applies the engine's background work and collects what the watcher hears, until `done` (told what
/// was heard so far) says the job went far enough, then the rest that is still to be heard.
pub(super) async fn heard_until(
    rig: &mut Rig,
    receiver: &mut outbox::Receiver,
    mut done: impl FnMut(&mut Rig, &[(String, Value)]) -> bool,
) -> Vec<(String, Value)> {
    let mut all = Vec::new();
    for _ in 0..500 {
        rig.core.apply_background();
        all.extend(heard(receiver).await);
        if done(rig, &all) {
            break;
        }
    }
    all.extend(heard(receiver).await);
    all
}

/// A client that hears the events the engine publishes, as a watcher does.
pub(super) fn watching(rig: &mut Rig) -> outbox::Receiver {
    let (outbox, receiver) = outbox::channel();
    let watcher = rig.core.connect(true, true, outbox).unwrap();
    rig.core
        .dispatch(
            &watcher,
            json!({"jsonrpc":"2.0","id":1,"method":"hello","params":{
            "client":"watcher","clientVersion":"1","protocolVersion":1}}),
        )
        .unwrap();
    rig.core.clients.get_mut(&watcher).unwrap().events = true;
    receiver
}

/// What the frames were asked of: the provider, the address and the model.
pub(super) type Asked = (String, Option<String>, Option<String>);

/// A program that makes a package of two files, or fails with a kind, and reports steps.
pub(super) struct StandIn {
    fails: Option<&'static str>,
    /// What the package holds, so two builds make two packages.
    payload: Vec<u8>,
    defect: Option<Defect>,
    /// The build waits for a message here after its first step.
    gate: Option<Mutex<mpsc::Receiver<()>>>,
    /// Making the frames fails with this kind.
    pub(super) frames_fail: Option<&'static str>,
    /// The frames it makes, by id.
    pub(super) frame_ids: Vec<&'static str>,
    /// What the next builds refuse, one each: a kind and the frame it is about, when it is about one.
    pub(super) refusals: Mutex<std::collections::VecDeque<(&'static str, Option<&'static str>)>>,
    /// The frames made again, with the attempt.
    pub(super) remade: Mutex<Vec<(String, u32)>>,
    pub(super) framed: Mutex<Vec<Asked>>,
    /// What the program says is installed: all of it, unless a test says otherwise.
    pub(super) models: std::result::Result<Vec<ModelState>, &'static str>,
    /// The frames the program makes before it fails with `frames_fail`.
    pub(super) frames_before_failing: usize,
    /// How many times `build` was invoked.
    pub(super) builds: AtomicUsize,
}

impl StandIn {
    pub(super) fn new(fails: Option<&'static str>, payload: Vec<u8>) -> Self {
        Self {
            fails,
            payload,
            defect: None,
            gate: None,
            frames_fail: None,
            frame_ids: vec!["A", "blink"],
            refusals: Mutex::default(),
            remade: Mutex::default(),
            framed: Mutex::default(),
            models: Ok(["onnxruntime", "face-detector", "face-landmarker"]
                .map(|id| ModelState {
                    id: id.to_owned(),
                    bytes: Some(1),
                    installed: true,
                    reason: None,
                })
                .to_vec()),
            frames_before_failing: 0,
            builds: AtomicUsize::new(0),
        }
    }
}

/// A program that makes no package.
pub(crate) fn failing() -> Arc<dyn AvatarBuilder> {
    Arc::new(StandIn::new(Some("build_failed"), Vec::new()))
}

impl AvatarBuilder for StandIn {
    fn build(&self, job: &BuildJob, step: &(dyn Fn(Step) + Sync)) -> Built {
        self.builds.fetch_add(1, Ordering::Relaxed);
        let at = |done| Step {
            stage: "frame".into(),
            done,
            total: 3,
        };
        step(at(1));
        if let Some(gate) = &self.gate {
            wait_at(gate);
        }
        step(at(2));
        assert!(job.frames.is_dir() && job.source.is_file());
        let unfinished = |name| std::fs::create_dir_all(job.out.with_file_name(name)).unwrap();
        if let Some(kind) = self.fails {
            unfinished(".package.building-x");
            return Err(kind.into());
        }
        if let Some((kind, frame)) = self.refusals.lock().unwrap().pop_front() {
            unfinished(".package.building-y");
            return Err(BuildError {
                kind,
                frame: frame.map(str::to_owned),
            });
        }
        let document = br#"{"format":"soyeht-avatar"}"#.to_vec();
        std::fs::create_dir_all(job.out.join("eyes")).unwrap();
        let mut files = Vec::new();
        for (path, bytes) in [("avatar.json", &document), ("eyes/half.png", &self.payload)] {
            std::fs::write(job.out.join(path), bytes).unwrap();
            files.push(AvatarPackageFile {
                path: path.into(),
                bytes: bytes.len().to_string(),
                sha256: hex_digest(bytes),
            });
        }
        let listed = |path: &str, bytes: &[u8]| AvatarPackageFile {
            path: path.into(),
            bytes: bytes.len().to_string(),
            sha256: hex_digest(bytes),
        };
        match self.defect {
            None | Some(Defect::WrongHash) => {}
            Some(Defect::WrongSha) => files[1].sha256 = hex_digest(b"another file"),
            Some(Defect::WrongSize) => files[1].bytes = "1".into(),
            // A file that is there, in the avatar's folder, and is not the package's.
            Some(Defect::OutOfTheFolder) => {
                files.push(listed(
                    "../source.png",
                    &std::fs::read(&job.source).unwrap(),
                ));
            }
            Some(Defect::Absolute) => files.push(listed(
                job.source.to_str().unwrap(),
                &std::fs::read(&job.source).unwrap(),
            )),
            Some(Defect::NoDocument) => {
                files.remove(0);
            }
            Some(Defect::TooManyFiles) => {
                for number in 0..soyeht_avatar::MAX_FILES {
                    std::fs::write(job.out.join(format!("{number}.png")), &document).unwrap();
                    files.push(listed(&format!("{number}.png"), &document));
                }
            }
        }
        let hash = match self.defect {
            Some(Defect::WrongHash) => "0".repeat(64),
            _ => soyeht_avatar::package_hash(
                files.iter().map(|f| (f.path.as_str(), f.sha256.as_str())),
            ),
        };
        Ok(BuildReport { hash, files })
    }

    fn remake_frame(&self, job: &FramesJob, frame: &str, attempt: u32) -> Installed {
        self.remade
            .lock()
            .unwrap()
            .push((frame.to_owned(), attempt));
        std::fs::copy(&job.source, job.out.join(format!("{frame}.png"))).unwrap();
        Ok(())
    }

    fn make_frames(&self, job: &FramesJob, step: &(dyn Fn(Step) + Sync)) -> Framed {
        self.framed.lock().unwrap().push((
            job.provider.clone(),
            job.endpoint.clone(),
            job.model.clone(),
        ));
        std::fs::create_dir_all(&job.out).unwrap();
        let total = u32::try_from(self.frame_ids.len()).unwrap();
        for (index, id) in self.frame_ids.iter().enumerate() {
            if let Some(kind) = self.frames_fail
                && index >= self.frames_before_failing
            {
                return Err(kind);
            }
            std::fs::copy(&job.source, job.out.join(format!("{id}.png"))).unwrap();
            step(Step {
                stage: "generate".into(),
                done: u32::try_from(index + 1).unwrap(),
                total,
            });
        }
        Ok(self.frame_ids.iter().map(|id| (*id).to_owned()).collect())
    }

    fn models(&self, _: &Path) -> std::result::Result<Vec<ModelState>, &'static str> {
        self.models.clone()
    }

    fn install_models(
        &self,
        _: &Path,
        _: &Path,
        _: &(dyn Fn(Step) + Sync),
    ) -> std::result::Result<Vec<ModelState>, &'static str> {
        Err("build_failed")
    }
}

pub(super) struct Builds(pub(super) Arc<StandIn>);

impl crate::hooks::Hooks for Builds {
    fn avatar_builder(&self) -> Option<Arc<dyn AvatarBuilder>> {
        Some(self.0.clone())
    }
}

/// The names in a folder, in order.
fn names_in(folder: &std::path::Path) -> Vec<String> {
    let names: std::collections::BTreeSet<_> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    names
        .iter()
        .map(|n| n.to_string_lossy().into_owned())
        .collect()
}

impl Rig {
    /// The engine builds with `payload` in its package, or fails with `fails`.
    fn builds(&mut self, fails: Option<&'static str>, payload: Vec<u8>) {
        self.builds_with(StandIn::new(fails, payload));
    }

    fn builds_with(&mut self, stand_in: StandIn) {
        self.core.hooks = Arc::new(Builds(Arc::new(stand_in)));
    }

    fn build(&mut self, avatar: &str) -> Result<Value> {
        let frames = self.directory.to_string_lossy().into_owned();
        self.call(
            "avatar.build",
            json!({"avatarId": avatar, "framesFolder": frames}),
        )
    }

    /// The state a build leaves when the engine stops before its job ends.
    fn left_running(&mut self, avatar: &str) {
        let running = soyeht_protocol::AvatarBuild {
            state: "building".into(),
            failure: None,
            package_hash: None,
            files: None,
        };
        crate::ports::StorePort::mutate(
            &mut self.core.store,
            "engine",
            "key",
            "avatar.build",
            |tx| {
                soyeht_store::avatars::set_build_in(tx, avatar, &running)?;
                Ok((json!({}), vec![]))
            },
        )
        .unwrap();
    }

    /// The build of `avatar` has failed with `kind` and holds no package.
    pub(super) fn assert_failed(&mut self, avatar: &str, kind: &str) {
        let build = self.build_of(avatar);
        assert_eq!(build["state"], "failed");
        assert_eq!(build["failure"], kind);
        assert!(build.get("packageHash").is_none() && build.get("files").is_none());
    }

    pub(super) fn build_of(&mut self, avatar: &str) -> Value {
        let listed = self.call("avatar.list", json!({})).unwrap();
        let found = listed["avatars"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["avatarId"] == avatar)
            .unwrap();
        found["build"].clone()
    }

    pub(super) fn read(
        &mut self,
        avatar: &str,
        hash: &str,
        path: &str,
        offset: u64,
        length: u64,
    ) -> Answer {
        self.outcome(
            &self.local.clone(),
            "avatar.package.read",
            json!({"avatarId": avatar, "packageHash": hash, "path": path,
                   "offset": offset.to_string(), "length": length.to_string()}),
        )
    }
}

#[test]
fn a_build_makes_a_package_that_is_read_back_in_ranges_under_its_hash() {
    let mut rig = Rig::new();
    let avatar = rig.avatar("Sabio").avatar_id;
    assert_eq!(rig.build_of(&avatar)["state"], "none");
    let payload: Vec<u8> = (0..600_000u32).map(|i| (i % 251) as u8).collect();
    rig.builds(None, payload.clone());
    let started = rig.build(&avatar).unwrap();
    assert_eq!(started["avatar"]["build"]["state"], "building");
    let build = rig.build_of(&avatar);
    assert_eq!(build["state"], "ready");
    let hash = build["packageHash"].as_str().unwrap().to_owned();
    let files: Vec<AvatarPackageFile> = serde_json::from_value(build["files"].clone()).unwrap();
    assert_eq!(
        hash,
        soyeht_avatar::package_hash(files.iter().map(|f| (f.path.as_str(), f.sha256.as_str())))
    );
    assert_eq!(build["files"].as_array().unwrap().len(), 2);
    assert!(build.get("failure").is_none());
    // The building state and then the ready one were both published.
    let states: Vec<_> = rig
        .changes()
        .iter()
        .map(|event| event["avatar"]["build"]["state"].clone())
        .collect();
    assert_eq!(states, ["none", "building", "ready"]);
    // The whole file in the ranges of an attachment, the last one short.
    let mut read_back = Vec::new();
    loop {
        let Outcome::Attachment {
            result,
            reference,
            bytes,
        } = rig
            .read(
                &avatar,
                &hash,
                "eyes/half.png",
                read_back.len() as u64,
                262_144,
            )
            .unwrap()
        else {
            panic!("a read answers with an attachment");
        };
        assert_eq!(result["size"], payload.len().to_string());
        assert_eq!(reference.mime_type, "image/png");
        assert_eq!(reference.bytes, bytes.len().to_string());
        read_back.extend_from_slice(&bytes);
        if read_back.len() == payload.len() {
            break;
        }
    }
    assert_eq!(read_back, payload);
    // What is refused: another package, a file the build does not list, a path out of it, an empty
    // or an oversized read, a start past the end, and a package nobody built.
    let refused = |answer: Answer| kind(&answer.map(|_| json!({})));
    assert_eq!(
        refused(rig.read(&avatar, &"0".repeat(64), "eyes/half.png", 0, 10)),
        ErrorKind::StaleVersion
    );
    for path in ["eyes/up.png", "../source.png", "/etc/passwd"] {
        assert_eq!(
            refused(rig.read(&avatar, &hash, path, 0, 10)),
            ErrorKind::NotFound,
            "{path}"
        );
    }
    for (offset, length) in [(0, 0), (0, 262_145), (600_000, 10)] {
        assert_eq!(
            refused(rig.read(&avatar, &hash, "eyes/half.png", offset, length)),
            ErrorKind::InvalidParams
        );
    }
    let other = rig.avatar("Other").avatar_id;
    assert_eq!(
        refused(rig.read(&other, &hash, "eyes/half.png", 0, 10)),
        ErrorKind::NotFound
    );
    // The package is on disk where the avatar's folder keeps it, and nothing of the build is left.
    let folder = rig.directory.join("avatars").join(&avatar);
    assert!(folder.join("package/avatar.json").is_file());
    assert_eq!(names_in(&folder), ["package", "source.png"]);
}

#[test]
fn a_build_that_fails_says_why_with_a_kind_and_a_later_build_replaces_the_package() {
    let mut rig = Rig::new();
    let avatar = rig.avatar("Sabio").avatar_id;
    rig.builds(Some("no_face"), vec![1; 10]);
    rig.build(&avatar).unwrap();
    rig.assert_failed(&avatar, "no_face");
    // A kind the contract does not list is `build_failed`, never the program's own word.
    rig.builds(Some("a message with /a/path"), vec![1; 10]);
    rig.build(&avatar).unwrap();
    assert_eq!(rig.build_of(&avatar)["failure"], "build_failed");
    // A frames folder that is not one is refused before anything changes.
    rig.builds(None, vec![2; 10]);
    for folder in ["relative/folder", "/no/such/folder/at/all"] {
        let refused = rig.call(
            "avatar.build",
            json!({"avatarId": avatar, "framesFolder": folder}),
        );
        assert_eq!(kind(&refused), ErrorKind::InvalidParams, "{folder}");
    }
    assert_eq!(rig.build_of(&avatar)["failure"], "build_failed");
    rig.build(&avatar).unwrap();
    let first = rig.build_of(&avatar)["packageHash"].clone();
    rig.builds(None, vec![3; 10]);
    rig.build(&avatar).unwrap();
    assert_ne!(rig.build_of(&avatar)["packageHash"], first);
    let unknown = rig.call(
        "avatar.build",
        json!({"avatarId": "nobody", "framesFolder": crate::test_paths::rooted_text("/")}),
    );
    assert_eq!(kind(&unknown), ErrorKind::NotFound);
}

#[test]
fn a_build_that_was_running_when_the_engine_stopped_is_failed_as_interrupted_and_none_is_deleted_while_it_runs()
 {
    let mut rig = Rig::new();
    let avatar = rig.avatar("Sabio").avatar_id;
    // The state a running build leaves: the engine stops before the job ends.
    rig.left_running(&avatar);
    assert_eq!(kind(&rig.build(&avatar)), ErrorKind::PaneBusy);
    assert_eq!(
        kind(&rig.call("avatar.delete", json!({"avatarId": avatar}))),
        ErrorKind::PaneBusy
    );
    std::fs::create_dir_all(
        rig.directory
            .join("avatars")
            .join(&avatar)
            .join("package.building"),
    )
    .unwrap();
    rig.restart();
    let build = rig.build_of(&avatar);
    assert_eq!(
        (build["state"].as_str(), build["failure"].as_str()),
        (Some("failed"), Some("interrupted"))
    );
    assert_eq!(
        rig.changes().last().unwrap()["avatar"]["build"]["failure"],
        "interrupted"
    );
    assert!(
        !rig.directory
            .join("avatars")
            .join(&avatar)
            .join("package.building")
            .exists()
    );
    // It can be built again.
    rig.builds(None, vec![5; 10]);
    rig.build(&avatar).unwrap();
    assert_eq!(rig.build_of(&avatar)["state"], "ready");
}

/// Every package a program can report wrongly is refused as `package`, and nothing of it stays.
#[test]
fn a_package_the_engine_cannot_check_is_refused_and_leaves_nothing_in_the_avatars_folder() {
    let mut rig = Rig::new();
    let avatar = rig.avatar("Sabio").avatar_id;
    let folder = rig.directory.join("avatars").join(&avatar);
    for defect in [
        Defect::WrongSha,
        Defect::WrongSize,
        Defect::OutOfTheFolder,
        Defect::Absolute,
        Defect::NoDocument,
        Defect::TooManyFiles,
        Defect::WrongHash,
    ] {
        let mut stand_in = StandIn::new(None, vec![9; 100]);
        stand_in.defect = Some(defect);
        rig.builds_with(stand_in);
        rig.build(&avatar).unwrap();
        rig.assert_failed(&avatar, "package");
        assert_eq!(names_in(&folder), ["source.png"], "{}", defect as u8);
    }
    // The same program, right, is a package.
    rig.builds(None, vec![9; 100]);
    rig.build(&avatar).unwrap();
    assert_eq!(rig.build_of(&avatar)["state"], "ready");
}

#[test]
fn a_folder_a_build_left_and_a_package_nobody_listed_are_swept_when_the_engine_starts() {
    let mut rig = Rig::new();
    let avatar = rig.avatar("Sabio").avatar_id;
    let folder = rig.directory.join("avatars").join(&avatar);
    for name in [
        "package.building-one",
        ".package.building-one.building-4242",
        "frames.building-one",
        "package",
    ] {
        std::fs::create_dir_all(folder.join(name)).unwrap();
    }
    std::fs::write(folder.join("build-progress-an-earlier-build.json"), b"{}").unwrap();
    rig.left_running(&avatar);
    rig.restart();
    assert_eq!(rig.build_of(&avatar)["failure"], "interrupted");
    assert_eq!(names_in(&folder), ["source.png"]);
}

#[test]
fn only_one_build_runs_at_a_time() {
    let mut rig = Rig::new();
    let (first, second) = (rig.avatar("One").avatar_id, rig.avatar("Two").avatar_id);
    rig.left_running(&first);
    assert_eq!(kind(&rig.build(&second)), ErrorKind::PaneBusy);
    assert_eq!(rig.build_of(&second)["state"], "none");
}

/// Frames the watcher was sent since the last call, as `(method, detail)`.
pub(super) async fn heard(receiver: &mut outbox::Receiver) -> Vec<(String, Value)> {
    let mut found = Vec::new();
    while let Ok(Ok(Some(packet))) =
        tokio::time::timeout(std::time::Duration::from_millis(20), receiver.next()).await
    {
        if let soyeht_protocol::frame::Frame::Json(bytes) = packet.frame {
            let value: Value = serde_json::from_slice(&bytes).unwrap();
            let method = value["method"].as_str().unwrap().to_owned();
            found.push((method, value["params"].clone()));
        }
    }
    found
}

/// The build on a thread of its own, as the engine runs it: the program is held at its first step
/// while the lock is free and requests are answered, the step is published when the tick applies
/// it, and the end follows the steps.
#[tokio::test]
async fn a_build_runs_on_its_own_thread_and_its_steps_arrive_before_its_end() {
    let mut rig = Rig::new();
    rig.core.background = crate::offload::Background::default();
    let avatar = rig.avatar("Sabio").avatar_id;
    let mut receiver = watching(&mut rig);
    let (release, gate) = mpsc::channel();
    let mut stand_in = StandIn::new(None, vec![4; 10]);
    stand_in.gate = Some(Mutex::new(gate));
    rig.builds_with(stand_in);
    let started = rig.build(&avatar).unwrap();
    assert_eq!(started["avatar"]["build"]["state"], "building");
    // The program is blocked, yet the engine answers, and the build is running: its key is active.
    assert!(
        rig.core
            .background
            .is_active(&format!("avatar-build:{avatar}"))
    );
    assert_eq!(rig.build_of(&avatar)["state"], "building");
    let mut first = Vec::new();
    for _ in 0..500 {
        rig.core.apply_background();
        first.extend(heard(&mut receiver).await);
        if first
            .iter()
            .any(|(method, _)| method == "avatar.build.progress")
        {
            break;
        }
    }
    assert_eq!(rig.build_of(&avatar)["state"], "building");
    // The first step was published while the program is still held: steps are not kept until the
    // program returns.
    assert!(first.iter().any(|(method, params)| {
        method == "avatar.build.progress" && params["done"] == 1 && params["avatarId"] == avatar
    }));
    assert!(
        rig.core
            .background
            .is_active(&format!("avatar-build:{avatar}"))
    );
    release.send(()).unwrap();
    let mut rest = Vec::new();
    for _ in 0..500 {
        rig.core.apply_background();
        rest.extend(heard(&mut receiver).await);
        if rig.build_of(&avatar)["state"] == "ready" && !rest.is_empty() {
            break;
        }
    }
    let all: Vec<_> = first
        .into_iter()
        .chain(rest)
        .filter(|(method, _)| method != "auth.challenge")
        .collect();
    let seen: Vec<(String, Value)> = all
        .iter()
        .map(|(method, params)| {
            let detail = match method.as_str() {
                "avatar.build.progress" => json!([
                    params["stage"],
                    params["done"],
                    params["total"],
                    params["avatarId"]
                ]),
                _ => params["avatar"]["build"]["state"].clone(),
            };
            (method.clone(), detail)
        })
        .collect();
    assert_eq!(
        seen,
        [
            ("avatar.changed".to_owned(), json!("building")),
            (
                "avatar.build.progress".to_owned(),
                json!(["frame", 1, 3, avatar])
            ),
            (
                "avatar.build.progress".to_owned(),
                json!(["frame", 2, 3, avatar])
            ),
            ("avatar.changed".to_owned(), json!("ready")),
        ]
    );
    // A step is not an event of the log.
    assert!(
        rig.core
            .store
            .replay(0)
            .unwrap()
            .1
            .iter()
            .all(|event| event.method != "avatar.build.progress")
    );
}

/// The path of a listed file is checked before any file is read: a path that leaves the package, an
/// absolute one, an empty one and one with a dot in it are `path`, though the file is there.
#[test]
fn a_listed_path_that_is_not_plain_is_refused_before_anything_is_read() {
    let out = soyeht_platform::testing::scratch_dir("avatar-build-verify");
    std::fs::write(out.join("a.png"), b"x").unwrap();
    std::fs::write(out.join("avatar.json"), b"{}").unwrap();
    let file = |path: &str| AvatarPackageFile {
        path: path.into(),
        bytes: "1".into(),
        sha256: hex_digest(b"x"),
    };
    for path in ["../a.png", "./a.png", "", "x/../a.png"] {
        let report = BuildReport {
            hash: String::new(),
            files: vec![file(path), file("avatar.json")],
        };
        assert_eq!(
            crate::avatars::build::verify(&out, &report),
            Err("path"),
            "{path:?}"
        );
    }
}

#[test]
fn a_refused_precheck_or_held_back_job_leaves_the_earlier_package_and_a_later_failure_clears_it() {
    let mut rig = Rig::new();
    let avatar = rig.avatar("Sabio").avatar_id;
    rig.builds(None, vec![7; 10]);
    rig.build(&avatar).unwrap();
    let before = rig.build_of(&avatar);
    let hash = before["packageHash"].as_str().unwrap().to_owned();
    let package = rig.directory.join("avatars").join(&avatar).join("package");
    // Missing model refuses before writing `building`, keeping the ready package readable.
    let mut missing_model = StandIn::new(None, vec![8; 10]);
    missing_model.models = Ok(vec![ModelState {
        id: "face-detector".into(),
        bytes: Some(1),
        installed: false,
        reason: None,
    }]);
    rig.builds_with(missing_model);
    assert_eq!(kind(&rig.build(&avatar)), ErrorKind::TransitionRefused);
    assert_eq!(rig.build_of(&avatar), before);
    assert!(rig.read(&avatar, &hash, "avatar.json", 0, 64).is_ok());
    // A held-back background key refuses before writing `building` too.
    rig.core.background = crate::offload::Background::default();
    rig.builds(None, vec![8; 10]);
    let key = format!("avatar-build:{avatar}");
    rig.core
        .spawn_background(
            key.clone(),
            || Ok(()),
            |_, _| Err(errors::internal("hold back")),
        )
        .unwrap();
    for _ in 0..500 {
        rig.core.apply_background();
        if !rig.core.background.accepts(&key) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(!rig.core.background.accepts(&key));
    assert_eq!(kind(&rig.build(&avatar)), ErrorKind::PaneBusy);
    assert_eq!(rig.build_of(&avatar), before);
    assert!(package.is_dir());
    // A failure after the old package is cleared ends `failed` with no package.
    rig.core.background = crate::offload::Background::inline();
    rig.builds(Some("no_face"), vec![8; 10]);
    rig.build(&avatar).unwrap();
    rig.assert_failed(&avatar, "no_face");
    assert!(!package.exists());
}

#[test]
fn a_replayed_build_request_does_not_start_a_second_job() {
    let mut rig = Rig::new();
    let avatar = rig.avatar("Sabio").avatar_id;
    let frames = rig.directory.to_string_lossy().into_owned();
    let stand_in = Arc::new(StandIn::new(None, vec![6; 10]));
    rig.core.hooks = Arc::new(Builds(Arc::clone(&stand_in)));
    let build_params = json!({"avatarId": avatar, "framesFolder": frames,
        "idempotencyKey": "build-replay-key"});
    let first = rig.call("avatar.build", build_params.clone()).unwrap();
    let events_after_first = rig.changes().len();
    let replay = rig.call("avatar.build", build_params).unwrap();
    assert_eq!(replay, first);
    assert_eq!(stand_in.builds.load(Ordering::Relaxed), 1);
    assert_eq!(rig.build_of(&avatar)["state"], "ready");
    assert_eq!(rig.changes().len(), events_after_first);
    // Same for `avatar.frames.generate`.
    let gen_params = json!({"avatarId": avatar, "providerId": "qwen-image-2.1-comfyui",
        "idempotencyKey": "frames-replay-key"});
    let first = rig
        .call("avatar.frames.generate", gen_params.clone())
        .unwrap();
    let replay = rig.call("avatar.frames.generate", gen_params).unwrap();
    assert_eq!(replay, first);
    assert_eq!(stand_in.builds.load(Ordering::Relaxed), 2);
    assert_eq!(stand_in.framed.lock().unwrap().len(), 1);
}

#[test]
fn a_failed_or_timed_out_build_sweeps_hidden_building_folders() {
    let mut rig = Rig::new();
    let avatar = rig.avatar("Sabio").avatar_id;
    let folder = rig.directory.join("avatars").join(&avatar);
    for kind in ["no_face", "timed_out"] {
        rig.builds(Some(kind), vec![1; 10]);
        rig.build(&avatar).unwrap();
        rig.assert_failed(&avatar, kind);
        assert_eq!(names_in(&folder), ["source.png"], "{kind}");
    }
}
