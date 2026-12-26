//! `soyeht` with stand-ins for the tools of the service manager.
#![allow(clippy::unwrap_used)]

use std::{
    path::Path,
    process::{Command, Stdio},
};

/// A `soyeht` with its own home and the tools of `tools` as the only ones the
/// service manager's commands can be found among, so nothing of this machine is asked or started.
pub fn start_in(
    home: &Path,
    tools: &Path,
    directory: &Path,
    arguments: &[&str],
) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_soyeht"))
        .args(["--profile", "dev", "--data-dir"])
        .arg(directory)
        .args(arguments)
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("XDG_DATA_HOME")
        .env_remove("XDG_STATE_HOME")
        .env("HOME", home)
        // Only the stand-ins: the real service manager, with the real labels, is out of reach.
        .env("PATH", tools)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

/// A `launchctl` and a `systemctl` (shell scripts that call nothing outside the shell) that answer `script` (a shell `case` on their arguments).
pub fn tools(directory: &Path, script: &str) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let tools = directory.join("tools");
    std::fs::create_dir_all(&tools).unwrap();
    for name in ["launchctl", "systemctl"] {
        let file = tools.join(name);
        std::fs::write(
            &file,
            format!("#!/bin/sh\ncase \" $* \" in\n{script}\nesac\n"),
        )
        .unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    tools
}
