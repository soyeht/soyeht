//! Asks the person's login shell for its `PATH`.
//!
//! An app started from the desktop does not inherit the `PATH` a terminal has, so the engine
//! asks an interactive login shell for it. Only Unix has such shells.

use super::LaunchPathIssue;
use std::{
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

const PATH_PROBE_BYTES: usize = 64 * 1024;
/// What a shell's start-up files may say on standard error.
const PATH_PROBE_NOISE_BYTES: usize = 1 << 20;
const PATH_PROBE_TIMEOUT: Duration = Duration::from_secs(5);
const PATH_START: u8 = 0x1e;
const PATH_END: u8 = 0x1f;
const POSIX_PATH_COMMAND: &str = "printf '\\036%s\\037' \"$PATH\"";
const FISH_PATH_COMMAND: &str = "printf '\\036%s\\037' (string join : $PATH)";

#[derive(Debug, Eq, PartialEq)]
struct ShellProbe {
    executable: PathBuf,
    command: &'static str,
}

fn probe_output(bytes: &[u8]) -> Option<String> {
    let start = bytes.iter().rposition(|byte| *byte == PATH_START)? + 1;
    let end = bytes[start..].iter().position(|byte| *byte == PATH_END)? + start;
    let path = std::str::from_utf8(&bytes[start..end]).ok()?;
    (!path.is_empty() && !path.contains('\0')).then(|| path.into())
}

/// The person's shell, by the rule every caller shares (`soyeht_platform::user::preferred_shell`),
/// checked for what the probe needs: one it can ask, that exists. A host with no shell at all
/// leaves the engine as it is without one: its own `PATH`.
fn supported_shell() -> Result<ShellProbe, LaunchPathIssue> {
    let shell =
        soyeht_platform::user::preferred_shell().map_err(|_| LaunchPathIssue::MissingShell)?;
    probe_of(shell)
}

fn probe_of(shell: PathBuf) -> Result<ShellProbe, LaunchPathIssue> {
    let command = shell_command(&shell).ok_or(LaunchPathIssue::UnsupportedShell)?;
    let metadata = shell
        .metadata()
        .map_err(|_| LaunchPathIssue::UnavailableShell)?;
    if !metadata.is_file() || metadata.permissions().mode() & 0o111 == 0 {
        return Err(LaunchPathIssue::UnavailableShell);
    }
    Ok(ShellProbe {
        executable: shell,
        command,
    })
}

fn shell_command(shell: &Path) -> Option<&'static str> {
    let name = shell
        .is_absolute()
        .then(|| shell.file_name()?.to_str())
        .flatten()?;
    match name {
        "bash" | "zsh" => Some(POSIX_PATH_COMMAND),
        "fish" => Some(FISH_PATH_COMMAND),
        _ => None,
    }
}

fn run_probe_command(
    shell: &Path,
    command: &str,
    timeout: Duration,
) -> Result<String, LaunchPathIssue> {
    let mut probe = Command::new(shell);
    probe.args(["-l", "-i", "-c", command]);
    let mut limits = soyeht_process::Limits::new(timeout, PATH_PROBE_BYTES);
    limits.stderr_bytes = PATH_PROBE_NOISE_BYTES;
    // What a start-up file left running may hold the output for a while after the shell ended.
    limits.streams_until_timeout = true;
    // A session of its own: an interactive shell with a terminal it is not in front of stops.
    let output =
        soyeht_process::run_in_new_session(probe, limits).map_err(|error| match error {
            soyeht_process::Error::TimedOut { .. } => LaunchPathIssue::ProbeTimedOut,
            soyeht_process::Error::OutputTooLarge { .. } => LaunchPathIssue::OutputTooLarge,
            // The typed issue is the report; the shell's output is not logged.
            _ => LaunchPathIssue::ProbeFailed,
        })?;
    if !output.success() {
        return Err(LaunchPathIssue::ProbeFailed);
    }
    probe_output(&output.stdout).ok_or(LaunchPathIssue::InvalidOutput)
}

/// The `PATH` an interactive login shell of the person has.
pub(super) fn login_shell_path() -> Result<String, LaunchPathIssue> {
    let shell = supported_shell()?;
    run_probe_command(&shell.executable, shell.command, PATH_PROBE_TIMEOUT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn path_probe_ignores_shell_banner_and_requires_bounded_markers() {
        assert_eq!(
            probe_output(b"banner\n\x1e/usr/local/bin:/usr/bin\x1ftrailer"),
            Some("/usr/local/bin:/usr/bin".into())
        );
        assert_eq!(probe_output(b"banner only"), None);
        assert_eq!(probe_output(b"\x1e\x1f"), None);
    }

    /// Asks a shell that answers at once and leaves a program holding its output for
    /// `holding` seconds.
    fn ask_leaving_a_holder(holding: u32, timeout: Duration) -> Result<String, LaunchPathIssue> {
        let command = format!("{POSIX_PATH_COMMAND}; sleep {holding} &");
        run_probe_command(Path::new("/bin/bash"), &command, timeout)
    }

    #[test]
    fn a_background_stdout_holder_cannot_extend_the_probe_deadline() {
        let started = Instant::now();
        assert_eq!(
            ask_leaving_a_holder(30, Duration::from_secs(3)),
            Err(LaunchPathIssue::ProbeTimedOut)
        );
        assert!(started.elapsed() < Duration::from_secs(20));
    }

    #[test]
    fn a_holder_that_ends_before_the_probe_deadline_does_not_lose_the_answer() {
        // Longer than the runner waits for a stream of any other command.
        assert!(ask_leaving_a_holder(2, Duration::from_secs(60)).is_ok());
    }

    #[test]
    fn a_shell_the_probe_can_ask_is_accepted() {
        let bash = Path::new("/bin/bash");
        if !bash.is_file() {
            return;
        }
        let probe = probe_of(bash.into()).unwrap();
        assert_eq!(probe.executable, bash);
        assert_eq!(probe.command, POSIX_PATH_COMMAND);
    }

    #[test]
    fn a_shell_the_probe_cannot_ask_or_cannot_find_is_a_named_issue() {
        assert_eq!(
            probe_of("/bin/tcsh".into()).unwrap_err(),
            LaunchPathIssue::UnsupportedShell
        );
        assert_eq!(
            probe_of("/nowhere/zsh".into()).unwrap_err(),
            LaunchPathIssue::UnavailableShell
        );
        // The last fallback of the shared rule is not one the probe knows how to ask.
        assert_eq!(
            probe_of("/bin/sh".into()).unwrap_err(),
            LaunchPathIssue::UnsupportedShell
        );
    }

    #[test]
    fn the_probe_is_offered_the_preferred_shell() {
        // One rule: this host's preferred shell is what the probe is offered. Terminals start the
        // same shell on Linux; on macOS they always start `zsh`, which the supervisor decides.
        let preferred = soyeht_platform::user::preferred_shell().unwrap();
        match supported_shell() {
            Ok(probe) => assert_eq!(probe.executable, preferred),
            Err(issue) => assert!(
                matches!(
                    issue,
                    LaunchPathIssue::UnsupportedShell | LaunchPathIssue::UnavailableShell
                ),
                "{issue:?}"
            ),
        }
    }

    #[test]
    fn supported_login_shells_use_their_native_path_expression() {
        assert_eq!(
            shell_command(Path::new("/bin/zsh")),
            Some(POSIX_PATH_COMMAND)
        );
        assert_eq!(
            shell_command(Path::new("/bin/bash")),
            Some(POSIX_PATH_COMMAND)
        );
        assert_eq!(
            shell_command(Path::new("/opt/homebrew/bin/fish")),
            Some(FISH_PATH_COMMAND)
        );
        assert_eq!(shell_command(Path::new("zsh")), None);
        assert_eq!(shell_command(Path::new("/bin/tcsh")), None);
    }
}
