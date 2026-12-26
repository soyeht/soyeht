//! `soyeht-engine --profile <name> --remove-power-helper`: asks the Mac's power helper to let go
//! and delete its folders, and does nothing else: no data folder, no socket, no log, nothing
//! printed. The uninstall runs it, because a signed helper answers only this program (ADR 0193).

use soyeht_platform::power::{self, helper};
use soyeht_protocol::data_directory::selected_profile;
use std::{ffi::OsStr, io, path::PathBuf, process::ExitCode, time::Duration};

/// How long the helper is given, for the connection and the answer together.
const WITHIN: Duration = Duration::from_secs(10);

/// The exit code when the command line asks for this: success only when the helper said it
/// removed itself. `None` when it does not ask, and the engine is to start. A command line that
/// asks for this together with anything else starts nothing either.
pub fn asked(arguments: impl IntoIterator<Item = String>) -> Option<ExitCode> {
    let removed = asked_with(arguments, |socket| power::remove_helper(socket, WITHIN))?;
    Some(if removed {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn asked_with(
    arguments: impl IntoIterator<Item = String>,
    remove: impl FnOnce(PathBuf) -> io::Result<()>,
) -> Option<bool> {
    let arguments: Vec<String> = arguments.into_iter().collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    if !arguments.contains(&helper::REMOVE_ARGUMENT) {
        return None;
    }
    let ["--profile", name, helper::REMOVE_ARGUMENT] = arguments[..] else {
        return Some(false);
    };
    let Ok(profile) = selected_profile(Some(OsStr::new(name))) else {
        return Some(false);
    };
    Some(remove(helper::socket_path(profile.powerd_launchd_label)).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use soyeht_protocol::profile::PROD;

    /// What a command line asks for, and the sockets the helper was asked at.
    fn run(arguments: &[&str], answers: bool) -> (Option<bool>, Vec<PathBuf>) {
        let mut asked_at = Vec::new();
        let arguments = arguments.iter().map(|argument| (*argument).to_owned());
        let done = asked_with(arguments, |socket| {
            asked_at.push(socket);
            answers
                .then_some(())
                .ok_or_else(|| io::ErrorKind::TimedOut.into())
        });
        (done, asked_at)
    }

    #[test]
    fn only_the_exact_command_line_says_remove_to_the_helper_of_its_profile() {
        let remove = helper::REMOVE_ARGUMENT;
        let helper_of_prod = vec![helper::socket_path(PROD.powerd_launchd_label)];
        let exact = ["--profile", PROD.name, remove];
        assert_eq!(run(&exact, true), (Some(true), helper_of_prod.clone()));
        assert_eq!(
            run(&exact, false),
            (Some(false), helper_of_prod),
            "no answer"
        );
        assert_eq!(run(&["--profile", PROD.name], true), (None, vec![]));
        for refused in [
            &[remove][..],
            &["--profile", "other", remove],
            &["--profile", PROD.name, remove, "--data-dir", "/d"],
        ] {
            assert_eq!(run(refused, true), (Some(false), vec![]), "{refused:?}");
        }
    }
}
