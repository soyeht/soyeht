//! The client against the real engine: it fetches a package the engine built, over the wire, while
//! plain requests are in flight on the same connection. The engine queues the frames of an
//! attachment with its answer and the plain answers on a queue it serves first, so a plain answer can
//! come between the frames and the answer that names them.
//!
//! It needs the engine programs (`soyeht-ptyd` and the test engine, built with the `test-hooks`
//! feature) in `SOYEHT_TEST_BIN_DIR`: without it the test does nothing and says nothing, and
//! `scripts/e2e_package_fetch.py` (the `desktop:e2e-package-fetch` step) runs it with the programs and
//! passes only when it printed that it fetched the package (`FETCHED`).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use soyeht_client::{
    Session,
    attachments::Upload,
    avatar_package::{Kept, Packages},
    transport,
};
use soyeht_protocol::{
    AttachmentRef, Avatar, AvatarBuildParams, AvatarCreateParams, AvatarListParams,
    AvatarListResult, EngineStatusParams, Request,
};
use std::{
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

/// The engine programs, stopped when the test ends.
struct Engine {
    children: Vec<Child>,
    directory: PathBuf,
}

impl Drop for Engine {
    fn drop(&mut self) {
        for child in self.children.iter_mut().rev() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}

fn programs() -> Option<PathBuf> {
    std::env::var_os("SOYEHT_TEST_BIN_DIR").map(PathBuf::from)
}

fn wait_for(what: &str, mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !ready() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The variables that point a program at `home`, an empty directory of this run. The engine
/// reads the subscription usage of its home's person when it starts (credential files, keychain,
/// browser cookies), which macOS privacy reports as the engine asking for other apps' data
/// (`scripts/tcc_guard.py`); an empty home has none. Rust's `home_dir()` reads `USERPROFILE` on
/// Windows, and the Cursor usage source `%APPDATA%`.
fn empty_home(home: &Path) -> Vec<(&'static str, PathBuf)> {
    if cfg!(windows) {
        let (roaming, local) = (home.join("AppData/Roaming"), home.join("AppData/Local"));
        std::fs::create_dir_all(&roaming).unwrap();
        std::fs::create_dir_all(&local).unwrap();
        vec![
            ("HOME", home.to_path_buf()),
            ("USERPROFILE", home.to_path_buf()),
            ("APPDATA", roaming),
            ("LOCALAPPDATA", local),
        ]
    } else {
        vec![("HOME", home.to_path_buf())]
    }
}

fn start() -> Engine {
    let directory = std::env::temp_dir().join(format!("sn-rs-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let home = directory.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let home_variables = empty_home(&home);
    let launch = |name: &str| {
        Command::new(programs().unwrap_or_default().join(name))
            .args(["--data-dir"])
            .arg(&directory)
            .args(if name == "soyeht-engine-test" {
                ["--listen", "127.0.0.1:0"].as_slice()
            } else {
                [].as_slice()
            })
            .envs(home_variables.iter().map(|(key, value)| (*key, value)))
            .env("SOYEHT_TEST_AVATAR_BUILDER", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap_or_else(|error| panic!("build the engine programs first: {name}: {error}"))
    };
    let mut engine = Engine {
        children: Vec::new(),
        directory: directory.clone(),
    };
    engine.children.push(launch("soyeht-ptyd"));
    wait_for("the supervisor", || directory.join("ptyd.sock").exists());
    engine.children.push(launch("soyeht-engine-test"));
    wait_for("the engine", || directory.join("engine.sock").exists());
    engine
}

fn picture() -> Vec<u8> {
    let mut png = Vec::new();
    image::DynamicImage::new_rgba8(8, 8)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    png
}

#[test]
fn a_package_the_engine_built_is_fetched_while_plain_requests_are_in_flight() {
    if programs().is_none() {
        return;
    }
    let engine = start();
    let (events, _inbox) = async_channel::unbounded();
    // The socket file is there a moment before the engine accepts on it.
    let mut link = None;
    wait_for("the engine to accept", || {
        link = transport::connect(&engine.directory.join("engine.sock")).ok();
        link.is_some()
    });
    let session = Session::open(link.unwrap(), events, None, Default::default()).unwrap();
    session.handshake("e2e-package-fetch").unwrap();
    let rpc = Arc::clone(&session.rpc);

    let png = picture();
    let reference = AttachmentRef {
        attachment_id: uuid::Uuid::new_v4().to_string(),
        mime_type: "image/png".into(),
        name: "face.png".into(),
        bytes: png.len().to_string(),
    };
    let created = rpc
        .call_with_uploads(
            &Request::AvatarCreate(AvatarCreateParams {
                name: "Ada".into(),
                kind: "uploaded".into(),
                picture: reference.clone(),
                image_provider: None,
                image_model: None,
                voice: None,
                idempotency_key: uuid::Uuid::new_v4().to_string(),
            }),
            &[Upload {
                reference,
                bytes: png,
            }],
        )
        .unwrap();
    let avatar_id = created["avatar"]["avatarId"].as_str().unwrap().to_owned();
    let frames = engine.directory.join("frames");
    std::fs::create_dir_all(&frames).unwrap();
    rpc.call(&Request::AvatarBuild(AvatarBuildParams {
        avatar_id: avatar_id.clone(),
        frames_folder: frames.to_string_lossy().into_owned(),
        idempotency_key: uuid::Uuid::new_v4().to_string(),
    }))
    .unwrap();
    let listed = |rpc: &soyeht_client::Session| -> Avatar {
        let list: AvatarListResult = serde_json::from_value(
            rpc.rpc
                .call(&Request::AvatarList(AvatarListParams {}))
                .unwrap(),
        )
        .unwrap();
        list.avatars.into_iter().next().unwrap()
    };
    wait_for("the build", || {
        listed(&session)
            .build
            .is_some_and(|build| build.state == "ready")
    });
    let avatar = listed(&session);
    assert_eq!(
        avatar.build.as_ref().unwrap().files.as_ref().unwrap().len(),
        3
    );

    // Plain requests keep going while the package is read, so their answers come between the
    // frames of an attachment and its answer.
    let fetching = Arc::new(AtomicBool::new(true));
    let answered = Arc::new(AtomicUsize::new(0));
    let plain: Vec<_> = (0..2)
        .map(|_| {
            let (rpc, fetching, answered) = (
                Arc::clone(&rpc),
                Arc::clone(&fetching),
                Arc::clone(&answered),
            );
            std::thread::spawn(move || {
                while fetching.load(Ordering::Relaxed) {
                    rpc.call(&Request::EngineStatus(EngineStatusParams {}))
                        .unwrap();
                    answered.fetch_add(1, Ordering::Relaxed);
                }
            })
        })
        .collect();
    let kept = engine.directory.join("faces");
    let packages = Packages::new(kept.clone());
    let outcome = packages.fetch(&avatar, &*rpc);
    fetching.store(false, Ordering::Relaxed);
    for thread in plain {
        thread.join().unwrap();
    }
    assert_eq!(outcome.unwrap(), Kept::Newly);
    assert!(answered.load(Ordering::Relaxed) > 0);
    assert_eq!(
        packages.kept_hash(&avatar_id),
        avatar.build.unwrap().package_hash
    );
    assert_eq!(
        std::fs::metadata(kept.join(&avatar_id).join("base.png"))
            .unwrap()
            .len(),
        600_000
    );
    // The connection is still the one that was opened.
    rpc.call(&Request::EngineStatus(EngineStatusParams {}))
        .unwrap();
    println!("FETCHED");
}
