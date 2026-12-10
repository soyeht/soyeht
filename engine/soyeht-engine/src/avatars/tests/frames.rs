//! Making the frames of an avatar with an image provider and building the package from them
//! (contract 19 section 10), through the engine's own dispatch, with a stand-in for the programs.

use super::*;

use super::build::{Builds, StandIn};
use std::sync::Arc;

impl Rig {
    fn generates_with(&mut self, stand_in: Arc<StandIn>) {
        self.core.hooks = Arc::new(Builds(stand_in));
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
    let folder = rig.directory.join("avatars").join(avatar);
    std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.trim_start_matches('.').starts_with("frames"))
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
        let mut stand_in = StandIn::new(None, vec![5; 10]);
        stand_in.frames_fail = Some(kind);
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

/// On a thread of its own, as the engine runs it: the pictures are announced one by one, then the
/// build's own steps follow, then the end.
#[tokio::test]
async fn the_pictures_are_announced_one_by_one_before_the_steps_of_the_build() {
    let mut rig = Rig::new();
    rig.core.background = crate::offload::Background::default();
    let avatar = rig.avatar("Sabio").avatar_id;
    let mut receiver = super::build::watching(&mut rig);
    rig.generates_with(Arc::new(StandIn::new(None, vec![5; 10])));
    rig.generate(&avatar).unwrap();
    let mut all = Vec::new();
    for _ in 0..500 {
        rig.core.apply_background();
        all.extend(super::build::heard(&mut receiver).await);
        if rig.build_of(&avatar)["state"] == "ready" {
            break;
        }
    }
    all.extend(super::build::heard(&mut receiver).await);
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
