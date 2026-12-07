//! The build of an avatar's package and its read, through the engine's own dispatch (contract 19
//! section 7), with a stand-in for the program that builds.

use super::*;

/// A program that makes a package of two files, or fails with a kind, and reports steps.
struct StandIn {
    fails: Option<&'static str>,
    /// What the package holds, so two builds make two packages.
    payload: Vec<u8>,
}

impl crate::avatar_builder::AvatarBuilder for StandIn {
    fn build(
        &self,
        job: &crate::avatar_builder::BuildJob,
        step: &mut dyn FnMut(crate::avatar_builder::Step),
    ) -> std::result::Result<crate::avatar_builder::BuildReport, &'static str> {
        for done in 1..=2 {
            step(crate::avatar_builder::Step {
                stage: "frame".into(),
                done,
                total: 3,
            });
        }
        assert!(job.frames.is_dir() && job.source.is_file());
        if let Some(kind) = self.fails {
            return Err(kind);
        }
        let document = br#"{"format":"soyeht-avatar"}"#.to_vec();
        std::fs::create_dir_all(job.out.join("eyes")).unwrap();
        let mut files = Vec::new();
        for (path, bytes) in [("avatar.json", &document), ("eyes/half.png", &self.payload)] {
            std::fs::write(job.out.join(path), bytes).unwrap();
            files.push(soyeht_protocol::AvatarPackageFile {
                path: path.into(),
                bytes: bytes.len().to_string(),
                sha256: hex_digest(bytes),
            });
        }
        Ok(crate::avatar_builder::BuildReport {
            hash: hex_digest(&self.payload),
            files,
        })
    }
}

struct Builds(std::sync::Arc<StandIn>);

impl crate::hooks::Hooks for Builds {
    fn avatar_builder(&self) -> Option<std::sync::Arc<dyn crate::avatar_builder::AvatarBuilder>> {
        Some(self.0.clone())
    }
}

impl Rig {
    /// The engine builds with `payload` in its package, or fails with `fails`.
    fn builds(&mut self, fails: Option<&'static str>, payload: Vec<u8>) {
        self.core.hooks =
            std::sync::Arc::new(Builds(std::sync::Arc::new(StandIn { fails, payload })));
    }

    fn build(&mut self, avatar: &str) -> Result<Value> {
        let frames = self.directory.to_string_lossy().into_owned();
        self.call(
            "avatar.build",
            json!({"avatarId": avatar, "framesFolder": frames}),
        )
    }

    fn build_of(&mut self, avatar: &str) -> Value {
        let listed = self.call("avatar.list", json!({})).unwrap();
        let found = listed["avatars"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["avatarId"] == avatar)
            .unwrap();
        found["build"].clone()
    }

    fn read(&mut self, avatar: &str, hash: &str, path: &str, offset: u64, length: u64) -> Answer {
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
    assert_eq!(hash, hex_digest(&payload));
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
    assert!(!folder.join("package.building").exists());
    assert!(!folder.join("build-progress.json").exists());
}

#[test]
fn a_build_that_fails_says_why_with_a_kind_and_a_later_build_replaces_the_package() {
    let mut rig = Rig::new();
    let avatar = rig.avatar("Sabio").avatar_id;
    rig.builds(Some("no_face"), vec![1; 10]);
    rig.build(&avatar).unwrap();
    let build = rig.build_of(&avatar);
    assert_eq!(
        (build["state"].as_str(), build["failure"].as_str()),
        (Some("failed"), Some("no_face"))
    );
    assert!(build.get("packageHash").is_none() && build.get("files").is_none());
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
        json!({"avatarId": "nobody", "framesFolder": "/"}),
    );
    assert_eq!(kind(&unknown), ErrorKind::NotFound);
}

#[test]
fn a_build_that_was_running_when_the_engine_stopped_is_failed_as_interrupted_and_none_is_deleted_while_it_runs()
 {
    let mut rig = Rig::new();
    let avatar = rig.avatar("Sabio").avatar_id;
    // The state a running build leaves: the engine stops before the job ends.
    let running = soyeht_protocol::AvatarBuild {
        state: "building".into(),
        failure: None,
        package_hash: None,
        files: None,
    };
    crate::ports::StorePort::mutate(&mut rig.core.store, "engine", "key", "avatar.build", |tx| {
        soyeht_store::avatars::set_build_in(tx, &avatar, &running)?;
        Ok((json!({}), vec![]))
    })
    .unwrap();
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

#[test]
fn each_step_the_build_reports_is_a_progress_event_and_none_is_written_to_the_log() {
    let mut rig = Rig::new();
    let avatar = rig.avatar("Sabio").avatar_id;
    let (outbox, receiver) = outbox::channel();
    std::mem::forget(receiver);
    let watcher = rig.core.connect(true, true, outbox.clone()).unwrap();
    rig.core
        .dispatch(
            &watcher,
            json!({"jsonrpc":"2.0","id":1,"method":"hello","params":{
            "client":"watcher","clientVersion":"1","protocolVersion":1}}),
        )
        .unwrap();
    // The watcher hears events from now on.
    rig.core.clients.get_mut(&watcher).unwrap().events = true;
    let before = outbox.queued();
    rig.builds(None, vec![4; 10]);
    rig.build(&avatar).unwrap();
    // The two changes of state were published at once; the steps wait for the tick like any
    // result of a job, and are published then (what is queued is a count of bytes).
    let states = outbox.queued();
    assert!(states > before);
    rig.core.apply_background();
    assert!(outbox.queued() > states);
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
