//! A message for a person from a program with no window and no terminal: the system's own alert
//! on a Mac and on Windows, whichever dialog tool the session has on Linux.

use soyeht_protocol::client_policy::UNINSTALL_FAILED_TITLE as TITLE;
use soyeht_service::{Commands, System};

/// Shows `text`. A system that can show nothing is left with the log.
pub(super) fn tell(commands: &impl Commands, system: System, text: &str) {
    let programs: Vec<(&str, Vec<String>)> = match system {
        System::Macos => {
            // The words go as arguments, never as script text.
            let script = [
                "on run argv",
                "display alert (item 1 of argv) message (item 2 of argv) as warning",
                "end run",
            ];
            let mut arguments: Vec<String> = script
                .iter()
                .flat_map(|line| ["-e".to_owned(), (*line).to_owned()])
                .collect();
            arguments.extend([TITLE.to_owned(), text.to_owned()]);
            vec![("/usr/bin/osascript", arguments)]
        }
        System::Linux => vec![
            (
                "zenity",
                vec![
                    "--error".to_owned(),
                    format!("--title={TITLE}"),
                    "--no-markup".to_owned(),
                    format!("--text={text}"),
                ],
            ),
            (
                "kdialog",
                vec![
                    "--title".to_owned(),
                    TITLE.to_owned(),
                    "--error".to_owned(),
                    text.to_owned(),
                ],
            ),
            ("notify-send", vec![TITLE.to_owned(), text.to_owned()]),
        ],
        System::Windows => {
            soyeht_platform::dialog::error(TITLE, text);
            return;
        }
    };
    for (program, arguments) in programs {
        let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
        // A tool this session does not have fails to run: the next one is tried.
        if commands
            .run(program, &arguments)
            .is_ok_and(|output| output.success)
        {
            return;
        }
    }
    soyeht_platform::log::event("uninstall.notice_not_shown", &[]);
}
