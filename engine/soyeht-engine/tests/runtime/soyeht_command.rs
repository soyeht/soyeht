//! The program `soyeht`, run against the rig's engine.

use super::*;

/// `soyeht ARGS` as a program in a terminal pane runs it, with `binding` as the pane's variable.
pub(super) fn soyeht_command(rig: &Rig, binding: Option<&str>, args: &[&str]) -> Command {
    let mut command = Command::new(sibling_binary("soyeht"));
    command
        .args(["--profile", "dev", "--data-dir"])
        .arg(&rig.path)
        .args(args)
        .env_clear();
    // A Windows program opens no socket without it.
    #[cfg(windows)]
    command.env("SystemRoot", std::env::var_os("SystemRoot").unwrap());
    if let Some(binding) = binding {
        command.env("SOYEHT_PANE_BINDING", binding);
    }
    command
}

pub(super) fn soyeht(rig: &Rig, binding: Option<&str>, args: &[&str]) -> std::process::Output {
    soyeht_command(rig, binding, args).output().unwrap()
}

pub(super) fn stderr(output: &std::process::Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}
