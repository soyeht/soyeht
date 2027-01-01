#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! `soyeht avatar`: the commands run with no engine, against a data directory of their own.

use serde_json::Value;
use soyeht_avatar::{EYE_IDS, Shape};
use soyeht_image::testing::{Scratch, Server};
use std::{collections::BTreeSet, fs, path::Path, process::Command};

fn rgba_png(width: u32, height: u32, pixel: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
    soyeht_image::testing::rgba_png(width, height, pixel).unwrap()
}

/// Runs `soyeht --data-dir DIR avatar ARGS` with `stdin` as its standard input.
fn avatar(data: &Path, args: &[&str], stdin: &str) -> (bool, Value, String) {
    let input = data.join("stdin.txt");
    fs::write(&input, stdin).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_soyeht"))
        .arg("--data-dir")
        .arg(data)
        .arg("avatar")
        .args(args)
        .stdin(fs::File::open(&input).unwrap())
        .output()
        .unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    let value = serde_json::from_str(&stdout).unwrap_or(Value::Null);
    (output.status.success(), value, stderr)
}

fn ids(frames: &Value, group: &str) -> BTreeSet<String> {
    frames["frames"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|frame| frame["group"] == group)
        .map(|frame| frame["id"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn the_frame_ids_are_the_ids_of_the_avatar_package() {
    let data = Scratch::new("avatar-cli");
    let (ok, frames, _) = avatar(&data.0, &["frames"], "");
    assert!(ok);
    assert_eq!(frames["frames"].as_array().unwrap().len(), 18);
    let mouths: BTreeSet<String> = Shape::ALL
        .iter()
        .filter(|shape| **shape != Shape::Rest)
        .map(|shape| shape.id().to_owned())
        .collect();
    assert_eq!(ids(&frames, "mouth"), mouths);
    let eyes: BTreeSet<String> = EYE_IDS.iter().map(|id| (*id).to_owned()).collect();
    let spec_eyes: BTreeSet<String> = ids(&frames, "eyes")
        .union(&ids(&frames, "blink"))
        .cloned()
        .collect();
    assert_eq!(spec_eyes, eyes);
    assert_eq!(ids(&frames, "resting").len(), 2);
}

#[test]
fn the_catalogue_lists_providers_and_the_person_stores_and_clears_a_key_without_it_being_shown() {
    let data = Scratch::new("avatar-cli");
    let (ok, listed, stderr) = avatar(&data.0, &["providers"], "");
    assert!(ok, "{stderr}");
    let providers = listed["providers"].as_array().unwrap();
    let cloud = providers.iter().find(|p| p["locality"] == "cloud").unwrap();
    let id = cloud["id"].as_str().unwrap();
    assert!(providers.iter().all(|p| p["keySet"] == false));
    assert!(providers.iter().all(|p| p.get("recipe").is_none()));

    let (ok, stored, stderr) = avatar(
        &data.0,
        &[
            "key",
            "set",
            id,
            "--endpoint",
            "https://api.example.test/v1",
        ],
        "sk-never-shown\nsecond line is never read\n",
    );
    assert!(ok, "{stderr}");
    assert_eq!(stored["address"], "api.example.test:443");
    assert!(!stored.to_string().contains("sk-never-shown"));
    let (_, listed, _) = avatar(&data.0, &["providers"], "");
    let after = listed["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == id)
        .unwrap()
        .clone();
    assert_eq!(after["keySet"], true);
    assert_eq!(after["keyHosts"][0], "api.example.test:443");
    assert!(!listed.to_string().contains("sk-never-shown"));

    let (ok, cleared, _) = avatar(
        &data.0,
        &["key", "clear", id, "--endpoint", "api.example.test:443"],
        "",
    );
    assert!(ok);
    assert_eq!(cleared["cleared"], 1);
    let (ok, again, _) = avatar(
        &data.0,
        &["key", "clear", id, "--endpoint", "api.example.test:443"],
        "",
    );
    assert!(ok);
    assert_eq!(again["cleared"], 0);
    let (_, listed, _) = avatar(&data.0, &["providers"], "");
    assert!(
        listed["providers"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["keySet"] == false)
    );
}

#[test]
fn a_key_is_stored_only_for_a_provider_that_uses_one() {
    let data = Scratch::new("avatar-cli");
    let (_, listed, _) = avatar(&data.0, &["providers"], "");
    let local = listed["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["needsKey"] == false)
        .unwrap()
        .clone();
    let (ok, _, stderr) = avatar(
        &data.0,
        &["key", "set", local["id"].as_str().unwrap()],
        "sk-x",
    );
    assert!(!ok);
    assert!(stderr.contains("does not use a key"), "{stderr}");
    let (ok, _, stderr) = avatar(&data.0, &["key", "set", "no-such-provider"], "sk-x");
    assert!(!ok);
    assert!(stderr.contains("no-such-provider"), "{stderr}");
}

#[test]
fn check_measures_an_edited_frame_against_its_source_and_names_what_is_wrong() {
    let data = Scratch::new("avatar-cli");
    let source = data.0.join("source.png");
    let good = data.0.join("good.png");
    let same = data.0.join("same.png");
    let base = |x: u32, y: u32| [(x % 200) as u8, (y % 200) as u8, 90, 255];
    fs::write(&source, rgba_png(128, 128, base)).unwrap();
    fs::write(&same, rgba_png(128, 128, base)).unwrap();
    fs::write(
        &good,
        rgba_png(128, 128, |x, y| {
            if (48..80).contains(&x) && (80..96).contains(&y) {
                [250, 20, 20, 255]
            } else {
                base(x, y)
            }
        }),
    )
    .unwrap();
    let source = source.to_str().unwrap();

    let (ok, report, stderr) = avatar(
        &data.0,
        &[
            "check",
            "--frame",
            "A",
            "--source",
            source,
            "--image",
            good.to_str().unwrap(),
            "--region",
            "40,72,48,32",
        ],
        "",
    );
    assert!(ok, "{stderr}");
    assert_eq!(report["ok"], true, "{report}");
    assert_eq!(report["changedBox"]["x"], 48);

    let (ok, report, _) = avatar(
        &data.0,
        &[
            "check",
            "--frame",
            "A",
            "--source",
            source,
            "--image",
            same.to_str().unwrap(),
        ],
        "",
    );
    assert!(ok);
    assert_eq!(report["ok"], false);
    assert_eq!(report["problems"][0], "unchanged");

    let (ok, _, stderr) = avatar(
        &data.0,
        &[
            "check", "--frame", "A", "--source", source, "--image", source, "--region", "1,2,3",
        ],
        "",
    );
    assert!(!ok);
    assert!(stderr.contains("--region"), "{stderr}");
}

#[test]
fn frame_refuses_what_it_cannot_do_before_it_calls_anything() {
    let data = Scratch::new("avatar-cli");
    let source = data.0.join("source.png");
    fs::write(&source, rgba_png(64, 64, |_, _| [1, 2, 3, 255])).unwrap();
    let source = source.to_str().unwrap();
    let out = data.0.join("out.png");
    let out = out.to_str().unwrap();
    for (args, expect) in [
        (vec!["--provider", "nope", "--frame", "A"], "nope"),
        (
            vec!["--provider", "qwen-image-2.1-comfyui", "--frame", "zzz"],
            "zzz",
        ),
        (
            vec!["--provider", "openai-compatible-image-edit", "--frame", "A"],
            "address",
        ),
        (
            vec![
                "--provider",
                "openai-compatible-image-edit",
                "--frame",
                "A",
                "--endpoint",
                "https://example.test/v1",
                "--model",
                "m",
            ],
            "key",
        ),
        (
            vec![
                "--provider",
                "openai-compatible-image-edit",
                "--frame",
                "A",
                "--endpoint",
                "https://example.test/v1",
                "--model",
                "m",
                "--seed",
                "3",
            ],
            "no seed",
        ),
        (
            vec![
                "--provider",
                "qwen-image-2.1-comfyui",
                "--frame",
                "A",
                "--model",
                "x",
            ],
            "no model",
        ),
    ] {
        let mut all = vec!["frame"];
        all.extend(args);
        all.extend(["--source", source, "--out", out]);
        let (ok, _, stderr) = avatar(&data.0, &all, "");
        assert!(!ok);
        assert!(stderr.contains(expect), "{expect}: {stderr}");
        // The engine that started the edit reads the kind from the last line of errors.
        let reported: Value = serde_json::from_str(stderr.lines().last().unwrap()).unwrap();
        let kind = reported["kind"].as_str().unwrap();
        assert!(soyeht_image::KINDS.contains(&kind), "{expect}: {kind}");
    }
    let (ok, _, stderr) = avatar(
        &data.0,
        &[
            "key",
            "set",
            "openai-compatible-image-edit",
            "--endpoint",
            "https://a.example.test/v1",
        ],
        "sk-for-a\n",
    );
    assert!(ok, "{stderr}");
    let (ok, _, stderr) = avatar(
        &data.0,
        &[
            "frame",
            "--provider",
            "openai-compatible-image-edit",
            "--frame",
            "A",
            "--endpoint",
            "https://b.example.test/v1",
            "--model",
            "m",
            "--source",
            source,
            "--out",
            out,
        ],
        "",
    );
    assert!(!ok);
    assert!(stderr.contains("not for this address"), "{stderr}");
    let (ok, _, stderr) = avatar(
        &data.0,
        &[
            "frame",
            "--provider",
            "qwen-image-2.1-comfyui",
            "--frame",
            "A",
            "--source",
            source,
            "--out",
            source,
        ],
        "",
    );
    assert!(!ok);
    assert!(stderr.contains("--out must not be the source"), "{stderr}");
}

/// A ComfyUI stand-in that answers each request by its path.
fn comfy_stand_in(picture: Vec<u8>) -> Server {
    Server::start(move |request| match request.path.split('?').next().unwrap_or("") {
        "/upload/image" => (200, br#"{"name":"stored.png"}"#.to_vec()),
        "/prompt" => (200, br#"{"prompt_id":"j"}"#.to_vec()),
        "/history/j" => (
            200,
            br#"{"j":{"status":{"status_str":"success","completed":true},"outputs":{"461":{"images":[{"filename":"o.png"}]}}}}"#.to_vec(),
        ),
        _ => (200, picture.clone()),
    })
    .unwrap()
}

#[test]
fn frame_makes_one_picture_with_the_provider_the_person_chose_and_writes_it() {
    let data = Scratch::new("avatar-cli");
    let source = data.0.join("source.png");
    let made = rgba_png(64, 32, |x, _| [x as u8, 9, 9, 255]);
    fs::write(&source, rgba_png(64, 32, |_, _| [1, 2, 3, 255])).unwrap();
    let server = comfy_stand_in(made.clone());
    let endpoint = server.url.clone();
    let out = data.0.join("frames").join("A.png");
    fs::create_dir_all(out.parent().unwrap()).unwrap();
    let (ok, result, stderr) = avatar(
        &data.0,
        &[
            "frame",
            "--provider",
            "qwen-image-2.1-comfyui",
            "--frame",
            "A",
            "--source",
            source.to_str().unwrap(),
            "--out",
            out.to_str().unwrap(),
            "--endpoint",
            &endpoint,
            "--seed",
            "5",
            "--extra",
            "Keep the head still.",
        ],
        "",
    );
    assert!(ok, "{stderr}");
    assert_eq!(fs::read(&out).unwrap(), made);
    assert_eq!(result["frame"], "A");
    assert_eq!(result["seed"], 5);
    assert_eq!(server.received().len(), 4);
    assert_eq!(
        (result["width"].clone(), result["height"].clone()),
        (64.into(), 32.into())
    );
}

#[test]
fn the_face_models_are_listed_and_neither_a_build_nor_a_check_of_a_face_runs_without_them() {
    let data = Scratch::new("avatar-build-cli");
    let (ok, status, stderr) = avatar(&data.0, &["models", "status"], "");
    assert!(ok, "{stderr}");
    let models = status["models"].as_array().unwrap();
    // The runtime first, then the two face models.
    assert_eq!(models.len(), 3);
    assert_eq!(models[0]["id"], "onnxruntime");
    for model in models {
        assert_eq!(model["installed"], false);
        assert!(model["bytes"].as_u64().unwrap() > 0);
        if model["id"] == "onnxruntime" {
            assert_eq!(model["license"], "MIT");
        } else {
            assert_eq!(model["license"], "Apache-2.0");
            assert_eq!(model["sha256"].as_str().unwrap().len(), 64);
        }
    }
    let picture = data.0.join("source.png");
    fs::write(&picture, rgba_png(300, 300, |_, _| [90, 70, 60, 255])).unwrap();
    let source = picture.to_str().unwrap();
    let frames = data.0.to_str().unwrap();
    let out = data.0.join("package");
    let (ok, _, stderr) = avatar(
        &data.0,
        &[
            "build",
            "--source",
            source,
            "--frames",
            frames,
            "--out",
            out.to_str().unwrap(),
        ],
        "",
    );
    assert!(!ok);
    assert!(stderr.contains("models install"), "{stderr}");
    assert!(!out.exists());
    // `check` still answers, and says that it could not look for a face.
    let (ok, report, stderr) = avatar(
        &data.0,
        &[
            "check", "--frame", "A", "--source", source, "--image", source,
        ],
        "",
    );
    assert!(ok, "{stderr}");
    assert_eq!(report["face"]["checked"], false);
    assert_eq!(report["face"]["reason"], "model_missing");
    assert!(
        report["face"]["detail"]
            .as_str()
            .is_some_and(|text| text.contains("models install"))
    );
    let (ok, _, stderr) = avatar(&data.0, &["models", "uninstall"], "");
    assert!(!ok);
    assert!(stderr.contains("avatar models status"), "{stderr}");
}

/// `soyeht` runs the program that finds faces from beside itself: with no such program next to it,
/// a build says so with the kind the engine reads, and `check` still answers.
/// A usage error of the program that builds reaches the person as it is, with no kind of a failed build
/// (the engine only reads a kind from a build that stopped).
#[test]
fn a_usage_error_of_the_build_program_has_no_kind() {
    let data = Scratch::new("avatar-build-cli");
    let (ok, _, stderr) = avatar(&data.0, &["build", "--nonsense", "x"], "");
    assert!(!ok);
    let said: Value = serde_json::from_str(stderr.trim_end().lines().last().unwrap()).unwrap();
    assert!(
        said["error"].as_str().unwrap().contains("--nonsense"),
        "{stderr}"
    );
    assert!(said.get("kind").is_none(), "{stderr}");
}

/// Runs a program this test wrote a moment ago. On Linux the start fails with "text file busy"
/// (`ETXTBSY`) while another test thread has forked and its child still holds the write descriptor of
/// the copy: the child lets it go when it execs, so the start is tried again, and only on that error
/// and only until the deadline.
fn output_when_not_busy(command: &mut Command) -> std::process::Output {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        match command.output() {
            Err(error)
                if error.kind() == std::io::ErrorKind::ExecutableFileBusy
                    && std::time::Instant::now() < deadline =>
            {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            other => return other.unwrap(),
        }
    }
}

/// `soyeht` runs the program that finds faces from beside itself: with no such program next to it,
/// a build says so with the kind the engine reads, and `check` still answers.
#[test]
fn soyeht_without_its_sibling_program_says_so_with_a_kind() {
    let data = Scratch::new("avatar-build-cli");
    let bin = data.0.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let alone = bin.join(Path::new(env!("CARGO_BIN_EXE_soyeht")).file_name().unwrap());
    fs::copy(env!("CARGO_BIN_EXE_soyeht"), &alone).unwrap();
    let run = |args: &[&str]| {
        output_when_not_busy(
            Command::new(&alone)
                .arg("--data-dir")
                .arg(&data.0)
                .arg("avatar")
                .args(args),
        )
    };
    let built = run(&["models", "status"]);
    assert!(!built.status.success());
    let said: Value = serde_json::from_slice(built.stderr.trim_ascii_end()).unwrap();
    assert_eq!(said["kind"], "build_program_missing");
    assert!(
        said["error"]
            .as_str()
            .unwrap()
            .contains("soyeht-avatar-build")
    );
}

/// The real program, run with the arguments the engine gives it (`soyeht_avatar::build_arguments`) and
/// no models installed, stops where the models are first needed: a flag that one side renames would
/// stop it earlier, with a usage error.
#[test]
fn the_build_program_takes_the_arguments_the_engine_gives_it() {
    let data = Scratch::new("avatar-build-arguments");
    let source = data.0.join("source.png");
    fs::write(&source, rgba_png(64, 64, |_, _| [90, 70, 60, 255])).unwrap();
    let frames = data.0.join("frames");
    fs::create_dir(&frames).unwrap();
    let arguments = soyeht_avatar::build_arguments(
        &data.0,
        &source,
        &frames,
        &data.0.join("package.building-1"),
        &data.0.join("build-progress-1.json"),
    );
    let output = Command::new(env!("CARGO_BIN_EXE_soyeht-avatar-build"))
        .args(arguments)
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    let said: Value = serde_json::from_str(stderr.trim_end().lines().last().unwrap()).unwrap();
    assert_eq!(said["kind"], "model_missing", "{stderr}");
}

#[test]
fn a_key_longer_than_its_bound_is_refused_without_storing_anything() {
    let data = Scratch::new("avatar-key-bound");
    let (_, listed, _) = avatar(&data.0, &["providers"], "");
    let id = listed["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["locality"] == "cloud")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (ok, _, stderr) = avatar(
        &data.0,
        &[
            "key",
            "set",
            &id,
            "--endpoint",
            "https://api.example.test/v1",
        ],
        &"k".repeat(2001),
    );
    assert!(!ok);
    assert!(stderr.contains("exceeds its bound"), "{stderr}");
    let (_, after, _) = avatar(&data.0, &["providers"], "");
    let providers = after["providers"].as_array().unwrap();
    assert!(providers.iter().all(|p| p["keySet"] == false));
}
