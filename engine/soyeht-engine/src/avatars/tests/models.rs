//! The face models through the engine's own dispatch (contract 19 section 9), with a stand-in for
//! the program that installs them.

use super::*;

use crate::avatar_builder::{
    AvatarBuilder, BuildJob, Built, Framed, FramesJob, Installed, ModelState, Step,
};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc,
};

/// A program that lists the runtime and the two face models, installs them, or fails with a kind.
struct StandIn {
    installed: Mutex<bool>,
    fails: Option<&'static str>,
    /// The install waits for a message here after its first step.
    gate: Option<Mutex<mpsc::Receiver<()>>>,
}

impl StandIn {
    fn new(fails: Option<&'static str>) -> Self {
        Self {
            installed: Mutex::new(false),
            fails,
            gate: None,
        }
    }
}

impl AvatarBuilder for StandIn {
    fn build(&self, _: &BuildJob, _: &(dyn Fn(Step) + Sync)) -> Built {
        Err("build_failed".into())
    }

    fn make_frames(&self, _: &FramesJob, _: &(dyn Fn(Step) + Sync)) -> Framed {
        Err("build_failed")
    }

    fn remake_frame(&self, _: &FramesJob, _: &str, _: u32) -> Installed {
        Err("build_failed")
    }

    fn models(&self, _: &Path) -> std::result::Result<Vec<ModelState>, &'static str> {
        let installed = *self.installed.lock().unwrap();
        let model = |id: &str, bytes| ModelState {
            id: id.into(),
            bytes: Some(bytes),
            installed,
            reason: None,
        };
        Ok(vec![
            model("onnxruntime", 16_755_432),
            model("face-detector", 418_475),
            model("face-landmarker", 4_921_016),
        ])
    }

    fn install_models(
        &self,
        _: &Path,
        _: &Path,
        step: &(dyn Fn(Step) + Sync),
    ) -> std::result::Result<Vec<ModelState>, &'static str> {
        let at = |stage: &str, done| Step {
            stage: stage.into(),
            done,
            total: 3,
        };
        step(at("onnxruntime", 0));
        if let Some(gate) = &self.gate {
            super::build::wait_at(gate);
        }
        step(at("face-detector", 1));
        if let Some(kind) = self.fails {
            return Err(kind);
        }
        *self.installed.lock().unwrap() = true;
        self.models(Path::new(""))
    }
}

struct Models(Arc<StandIn>);

impl crate::hooks::Hooks for Models {
    fn avatar_builder(&self) -> Option<Arc<dyn AvatarBuilder>> {
        Some(self.0.clone())
    }
}

impl Rig {
    fn installs_with(&mut self, stand_in: StandIn) {
        self.core.hooks = Arc::new(Models(Arc::new(stand_in)));
    }

    fn models(&mut self) -> Value {
        self.call("avatar.models.status", json!({})).unwrap()
    }
}

fn installed_of(status: &Value) -> Vec<bool> {
    status["models"]
        .as_array()
        .unwrap()
        .iter()
        .map(|model| model["installed"].as_bool().unwrap())
        .collect()
}

#[test]
fn the_status_lists_what_is_installed_and_an_install_makes_it_so() {
    let mut rig = Rig::new();
    rig.installs_with(StandIn::new(None));
    let before = rig.models();
    assert_eq!(installed_of(&before), [false, false, false]);
    assert_eq!(before["installing"], false);
    assert!(before.get("failure").is_none());
    assert_eq!(before["models"][1]["id"], "face-detector");
    assert_eq!(before["models"][1]["bytes"], "418475");
    // The answer is the state as the install starts; the work itself ran off the lock.
    let started = rig.call("avatar.models.install", json!({})).unwrap();
    assert_eq!(started["installing"], true);
    let after = rig.models();
    assert_eq!(installed_of(&after), [true, true, true]);
    assert_eq!(after["installing"], false);
    assert!(after.get("failure").is_none());
}

#[test]
fn an_install_that_fails_says_why_with_a_kind_and_can_be_tried_again() {
    let mut rig = Rig::new();
    rig.installs_with(StandIn::new(Some("model_download")));
    rig.call("avatar.models.install", json!({})).unwrap();
    let after = rig.models();
    assert_eq!(after["installing"], false);
    assert_eq!(after["failure"], "model_download");
    assert_eq!(installed_of(&after), [false, false, false]);
    // A word the contract does not list is the generic failure, never a message.
    rig.installs_with(StandIn::new(Some("a made up kind")));
    rig.call("avatar.models.install", json!({})).unwrap();
    assert_eq!(rig.models()["failure"], "build_failed");
    // A later install that works clears the failure.
    rig.installs_with(StandIn::new(None));
    rig.call("avatar.models.install", json!({})).unwrap();
    let ended = rig.models();
    assert!(ended.get("failure").is_none());
    assert_eq!(installed_of(&ended), [true, true, true]);
}

#[test]
fn an_agent_cannot_read_or_install_the_models() {
    let mut rig = Rig::new();
    rig.installs_with(StandIn::new(None));
    for role in [Role::Agent, Role::Chief] {
        let connection = rig.connect(role, None);
        for method in ["avatar.models.status", "avatar.models.install"] {
            let refused = rig.call_as(&connection, method, json!({}));
            assert_eq!(kind(&refused), ErrorKind::ForbiddenRole, "{method}");
        }
    }
}

/// The install on a thread of its own, as the engine runs it: a second one is refused while it
/// runs, the steps are published before its end, and the end carries what is installed.
#[tokio::test]
async fn an_install_runs_on_its_own_thread_one_at_a_time_and_its_steps_arrive_before_its_end() {
    let mut rig = Rig::new();
    rig.core.background = crate::offload::Background::default();
    let mut receiver = super::build::watching(&mut rig);
    let (release, gate) = mpsc::channel();
    let mut stand_in = StandIn::new(None);
    stand_in.gate = Some(Mutex::new(gate));
    rig.installs_with(stand_in);
    let started = rig.call("avatar.models.install", json!({})).unwrap();
    assert_eq!(started["installing"], true);
    // The program is held, yet the engine answers, and says an install runs.
    assert_eq!(rig.models()["installing"], true);
    let second = rig.call("avatar.models.install", json!({}));
    assert_eq!(kind(&second), ErrorKind::PaneBusy);
    let mut all = super::build::heard_until(&mut rig, &mut receiver, |_, heard| {
        heard
            .iter()
            .any(|(method, _)| method == "avatar.models.progress")
    })
    .await;
    // The first step was heard while the program is still held.
    assert_eq!(rig.models()["installing"], true);
    release.send(()).unwrap();
    all.extend(
        super::build::heard_until(&mut rig, &mut receiver, |rig, _| {
            rig.models()["installing"] == false
        })
        .await,
    );
    let seen: Vec<(String, Value)> = all
        .into_iter()
        .filter(|(method, _)| method.starts_with("avatar.models."))
        .map(|(method, params)| {
            let detail = match method.as_str() {
                "avatar.models.progress" => {
                    json!([params["stage"], params["done"], params["total"]])
                }
                _ => json!([params["installing"], installed_of(&params)]),
            };
            (method, detail)
        })
        .collect();
    assert_eq!(
        seen,
        [
            (
                "avatar.models.changed".to_owned(),
                json!([true, [false, false, false]])
            ),
            (
                "avatar.models.progress".to_owned(),
                json!(["onnxruntime", 0, 3])
            ),
            (
                "avatar.models.progress".to_owned(),
                json!(["face-detector", 1, 3])
            ),
            (
                "avatar.models.changed".to_owned(),
                json!([false, [true, true, true]])
            ),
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
            .all(|event| !event.method.starts_with("avatar.models."))
    );
}

/// What the status read off the lock does when it is applied (the work has been done already).
fn read_status(rig: &mut Rig) -> Box<dyn FnOnce(&mut Core) -> Answer + Send> {
    let Ok(Outcome::Offload(offload)) = crate::avatars::models::avatar_models_status(&mut rig.core)
    else {
        panic!("the status is read off the lock");
    };
    let (_, work, _) = offload.into_parts();
    work()
}

/// A status read off the lock while an install started was read before what the clients were told:
/// it is not the answer, and the status is read again.
#[test]
fn a_status_read_while_an_install_started_is_read_again_instead_of_answered() {
    let mut rig = Rig::new();
    rig.core.background = crate::offload::Background::default();
    rig.installs_with(StandIn::new(None));
    let applies = read_status(&mut rig);
    // An install starts while the status was being read.
    let (release, gate) = mpsc::channel::<()>();
    rig.core
        .spawn_background(
            crate::avatars::models::JOB_KEY.to_owned(),
            move || {
                Ok(gate
                    .recv_timeout(std::time::Duration::from_secs(30))
                    .is_ok())
            },
            |_, _| Ok(()),
        )
        .unwrap();
    assert!(matches!(applies(&mut rig.core), Ok(Outcome::Offload(_))));
    release.send(()).unwrap();
}

/// An install that started and ended while the status was read leaves `installing` as the read saw
/// it, and the clients were told twice: the status is read again.
#[test]
fn a_status_read_while_an_install_started_and_ended_is_read_again() {
    let mut rig = Rig::new();
    rig.installs_with(StandIn::new(None));
    let applies = read_status(&mut rig);
    // The rig runs a job as it starts it: this install starts and ends before the read is applied.
    rig.call("avatar.models.install", json!({})).unwrap();
    assert!(
        !rig.core
            .background
            .is_active(crate::avatars::models::JOB_KEY)
    );
    assert!(matches!(applies(&mut rig.core), Ok(Outcome::Offload(_))));
}

#[tokio::test]
async fn an_install_that_cannot_start_refuses_as_busy_and_publishes_nothing() {
    let mut rig = Rig::new();
    rig.core.background = crate::offload::Background::default();
    rig.installs_with(StandIn::new(None));
    let key = crate::avatars::models::JOB_KEY;
    let applied = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&applied);
    rig.core
        .spawn_background(
            key.to_owned(),
            || Ok(()),
            move |_, _| {
                flag.store(true, Ordering::Release);
                Err(errors::internal("hold back"))
            },
        )
        .unwrap();
    for _ in 0..500 {
        rig.core.apply_background();
        if applied.load(Ordering::Acquire) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(applied.load(Ordering::Acquire));
    assert!(!rig.core.background.is_active(key));
    assert!(!rig.core.background.accepts(key));
    let mut receiver = super::build::watching(&mut rig);
    let refused = rig.call("avatar.models.install", json!({}));
    assert_eq!(kind(&refused), ErrorKind::PaneBusy);
    let events: Vec<_> = super::build::heard(&mut receiver)
        .await
        .into_iter()
        .filter(|(method, _)| method.starts_with("avatar.models."))
        .collect();
    assert!(events.is_empty(), "{events:?}");
    assert_eq!(rig.models()["installing"], false);
}
