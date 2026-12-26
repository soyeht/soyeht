//! What a Mac's uninstall does about the power helper, the root daemon that keeps a laptop
//! running with its lid closed (ADR 0193, contract 27, section 4). The engine asks it to delete
//! its folders, the app takes its registration back, and what stayed is said. It runs after the
//! services are stopped, so the helper has already let go, and nothing here stops the uninstall.

use super::app;
use soyeht_platform::{log, power::helper::REMOVE_ARGUMENT};
use soyeht_protocol::client_policy::UNINSTALL_UNREGISTER_HELPER_FLAG;
use soyeht_service::{Commands, Component, Layout};
use std::{
    io,
    path::{Path, PathBuf},
    time::Duration,
};

/// How many looks, a second apart, the folders are given to go once the helper is stopped.
const LOOKS: u32 = 5;

/// Removes the helper of `layout`'s profile with the two programs of the app around
/// `executable`, and returns what stayed, each with how to remove it.
pub(super) fn forget(layout: &Layout, commands: &impl Commands, executable: &Path) -> Vec<String> {
    let folders = commands.power_helper_folders(layout.profile.powerd_launchd_label);
    // The helper makes a folder of its own only once it has run.
    let ran = folders.iter().any(|folder| is_there(folder));
    let programs = app::programs_of(layout, commands, executable).unwrap_or_else(|_| {
        log::event("uninstall.helper_app_unknown", &[]);
        None
    });
    let (mut removed, mut unregistered) = (false, None);
    if let Some(programs) = programs {
        removed = succeeds(
            commands,
            &programs.join(Component::Engine.program()),
            &["--profile", layout.profile.name, REMOVE_ARGUMENT],
        );
        unregistered = Some(succeeds(
            commands,
            &programs.join(layout.profile.mac_app_name),
            &[UNINSTALL_UNREGISTER_HELPER_FLAG],
        ));
    }
    // A helper that was asked to stop deletes its last folder on its way out.
    let looks = if unregistered == Some(true) { LOOKS } else { 0 };
    for _ in 0..looks {
        if !folders.iter().any(|folder| is_there(folder)) {
            break;
        }
        commands.pause(Duration::from_secs(1));
    }
    let stayed: Vec<PathBuf> = folders.into_iter().filter(|path| is_there(path)).collect();
    said(removed, unregistered, ran, &stayed)
}

/// What the person is told, from what the two programs answered and what is still there.
fn said(removed: bool, unregistered: Option<bool>, ran: bool, stayed: &[PathBuf]) -> Vec<String> {
    let mut said = Vec::new();
    if ran && !removed {
        said.push(
            "the power helper did not confirm that it let go: if this Mac does not go to sleep, \
             `pmset -g` shows SleepDisabled and `sudo pmset -a disablesleep 0` turns it off"
                .to_owned(),
        );
    }
    if !stayed.is_empty() {
        let folders: Vec<String> = stayed
            .iter()
            .map(|path| path.display().to_string())
            .collect();
        said.push(format!(
            "the power helper's folders, which are root's; remove them with: sudo rm -rf {}",
            folders.join(" ")
        ));
    }
    // With no app to ask, a helper that never ran may still wait for its approval, and nothing
    // here can tell: it is said only of one that ran.
    if unregistered == Some(false) || (unregistered.is_none() && ran) {
        said.push(
            "the power helper's registration could not be taken back: if Soyeht is listed in \
             System Settings, General, Login Items, turn it off there"
                .to_owned(),
        );
    }
    said
}

/// Whether anything is at `path`: false only when the system says there is nothing.
fn is_there(path: &Path) -> bool {
    !matches!(std::fs::symlink_metadata(path), Err(error) if error.kind() == io::ErrorKind::NotFound)
}

/// Whether the program ran and ended well, within the deadline of the runner.
fn succeeds(commands: &impl Commands, program: &Path, arguments: &[&str]) -> bool {
    program.to_str().is_some_and(|program| {
        commands
            .run(program, arguments)
            .is_ok_and(|ran| ran.success)
    })
}

#[cfg(test)]
mod tests;
