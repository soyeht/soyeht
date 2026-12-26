//! What the rig does with the log of its engine when it ends.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// The engine log of the rig at `rig` and its rotated files, those that are there.
fn logs(rig: &Path) -> impl Iterator<Item = PathBuf> {
    let rotated = (1..=4).map(|index| format!("engine.log.{index}"));
    std::iter::once("engine.log".to_owned())
        .chain(rotated)
        .map(move |name| rig.join(name))
        .filter(|log| log.exists())
}

/// The `engine.contract_mismatch` lines of the log.
pub(super) fn contract_mismatches(rig: &Path) -> Vec<String> {
    logs(rig)
        .filter_map(|log| fs::read_to_string(log).ok())
        .flat_map(|log| {
            log.lines()
                .filter(|line| line.contains("engine.contract_mismatch"))
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Where the log of the rig at `rig` stays when its test fails: in the build folder, since the
/// temporary folder is the one that goes.
pub fn kept_logs(rig: &Path) -> PathBuf {
    Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("failed-rigs")
        .join(rig.file_name().unwrap())
}

/// Copies the log out of the folder of a rig whose test failed, and says where it is in the output
/// of that test. It never panics: the test is failing already, and a second panic hides the first.
pub(super) fn keep(rig: &Path) {
    let kept = kept_logs(rig);
    let copied = fs::create_dir_all(&kept).and_then(|()| {
        logs(rig).try_for_each(|log| -> io::Result<()> {
            fs::copy(&log, kept.join(log.file_name().unwrap_or_default())).map(|_| ())
        })
    });
    match copied {
        Ok(()) => eprintln!("the engine log of this rig is kept in {}", kept.display()),
        Err(error) => eprintln!("the engine log of this rig could not be kept: {error}"),
    }
}
