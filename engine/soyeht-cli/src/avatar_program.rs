//! The program that finds faces, run from `soyeht` (ADR 0166, slice 9b). `soyeht-avatar-build` sits
//! beside this program; it is the only one that loads the ONNX Runtime, so `soyeht` itself links
//! nothing of it and needs no exception from the hardened runtime of a Mac (ADR 0120).

use serde_json::{Value, json};
use soyeht_cli::{Error, Result};
use soyeht_platform::log;
use soyeht_process::Limits;
use std::{path::Path, process::Command, time::Duration};

/// The most the program may print: its answer, and the lines of a build's progress.
const OUTPUT_BYTES: usize = 1 << 20;
/// The program's name; Windows adds `.exe`.
const PROGRAM: &str = "soyeht-avatar-build";
/// How long the check of one picture may take.
const FACE_DEADLINE: Duration = Duration::from_secs(120);

/// Runs `soyeht-avatar-build --data-dir DIRECTORY COMMAND ARGUMENTS` and returns what it printed.
/// What it wrote on standard error (the steps of a build) is passed on when it ends, and a failure
/// keeps the stable kind it gave.
pub fn run(
    directory: &Path,
    command: &str,
    arguments: &[&str],
    deadline: Duration,
) -> Result<Value> {
    let path = soyeht_platform::process::sibling_executable(PROGRAM).map_err(|error| {
        Error::AvatarProgram {
            message: format!("this program's own path is not known: {error}"),
            kind: Some("build_program_missing".into()),
            frame: None,
        }
    })?;
    if !path.is_file() {
        return Err(Error::AvatarProgram {
            message: format!("{PROGRAM} is not installed next to soyeht"),
            kind: Some("build_program_missing".into()),
            frame: None,
        });
    }
    let mut process = Command::new(path);
    process
        .arg("--data-dir")
        .arg(directory)
        .arg(command)
        .args(arguments);
    let output =
        soyeht_process::run(process, Limits::new(deadline, OUTPUT_BYTES)).map_err(|error| {
            Error::AvatarProgram {
                kind: error.timed_out().then(|| "timed_out".to_owned()),
                message: format!("{PROGRAM} did not finish: {error}"),
                frame: None,
            }
        })?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    if !output.success() {
        return Err(failure(&stderr));
    }
    pass_on(&stderr);
    Ok(serde_json::from_slice(&output.stdout)?)
}

fn failure(stderr: &str) -> Error {
    // The last line is the failure, which `main` prints; what came before it (the steps of a
    // build) goes to the person as it was written.
    let (steps, last) = stderr.trim_end().rsplit_once('\n').unwrap_or(("", stderr));
    pass_on(steps);
    // A line that says why is kept as it is, with the kind and frame it gave, if any (a usage
    // error has none). A program that ended with no line that parses (it was killed, it crashed)
    // is a failed build.
    if let Ok(said) = serde_json::from_str::<Value>(last) {
        return Error::AvatarProgram {
            message: said["error"]
                .as_str()
                .unwrap_or("the avatar program failed")
                .to_owned(),
            kind: said["kind"].as_str().map(str::to_owned),
            frame: said["frame"].as_str().map(str::to_owned),
        };
    }
    Error::AvatarProgram {
        message: "the avatar program ended with no word on why".to_owned(),
        kind: Some("build_failed".to_owned()),
        frame: None,
    }
}

/// The lines the program logged (the steps of a build), logged again here in the same form.
fn pass_on(lines: &str) {
    for line in lines.lines() {
        let Ok(Value::Object(fields)) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let Some(name) = fields.get("event").and_then(Value::as_str) else {
            continue;
        };
        let rest: Vec<(&str, &str)> = fields
            .iter()
            .filter(|(key, _)| key.as_str() != "event")
            .filter_map(|(key, value)| Some((key.as_str(), value.as_str()?)))
            .collect();
        log::event(name, &rest);
    }
}

/// Whether a face is found in the picture, for `check`: `checked` is false when the program could
/// not look, and then `reason` says why.
pub fn face(directory: &Path, image: &Path) -> Value {
    let image = image.display().to_string();
    match run(directory, "face", &["--image", &image], FACE_DEADLINE) {
        Ok(found) => found,
        Err(error) => json!({
            "checked": false,
            "reason": error.avatar_build_kind().unwrap_or("unavailable"),
            "detail": error.to_string(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn avatar_program_failure_keeps_refused_frame_in_report() {
        let report =
            failure(r#"{"error":"lips outside","kind":"lips_outside","frame":"A"}"#).report();
        assert_eq!(report["error"], "lips outside");
        assert_eq!(report["kind"], "lips_outside");
        assert_eq!(report["frame"], "A");
    }
}
