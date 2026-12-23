//! A message for a person from a program with no window and no terminal: the system's own alert
//! on a Mac and on Windows, whichever dialog tool the session has on Linux.

use soyeht_service::{Commands, Shown, System};

/// Shows `text` under `title` until the person closes it, and says whether a message was raised.
/// A system that can show nothing is left with the log.
pub(super) fn tell(commands: &impl Commands, system: System, title: &str, text: &str) -> bool {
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
            arguments.extend([title.to_owned(), text.to_owned()]);
            vec![("/usr/bin/osascript", arguments)]
        }
        System::Linux => vec![
            (
                "zenity",
                vec![
                    "--error".to_owned(),
                    format!("--title={title}"),
                    "--no-markup".to_owned(),
                    format!("--text={text}"),
                ],
            ),
            (
                "kdialog",
                vec![
                    "--title".to_owned(),
                    title.to_owned(),
                    "--error".to_owned(),
                    text.to_owned(),
                ],
            ),
            // Returns once the notification is queued: nothing says it was read.
            ("notify-send", vec![title.to_owned(), text.to_owned()]),
        ],
        System::Windows => {
            soyeht_platform::dialog::error(title, text);
            return true;
        }
    };
    for (program, arguments) in programs {
        let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
        match commands.show(program, &arguments) {
            Shown::Yes => return true,
            // A tool this session does not have fails: the next one is tried.
            Shown::No => {}
            // It was on the screen: a second message would only repeat it.
            Shown::Unanswered => return true,
        }
    }
    soyeht_platform::log::event("uninstall.notice_not_shown", &[]);
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use soyeht_service::CommandOutput;
    use std::cell::RefCell;

    /// Answers each message tool with the next of `answers`, and remembers which were asked.
    struct Dialogs {
        answers: RefCell<Vec<Shown>>,
        asked: RefCell<Vec<String>>,
    }

    impl Commands for Dialogs {
        fn run(&self, _: &str, _: &[&str]) -> soyeht_service::Result<CommandOutput> {
            panic!("a message has no deadline of a command")
        }

        fn show(&self, program: &str, _: &[&str]) -> Shown {
            self.asked.borrow_mut().push(program.to_owned());
            self.answers.borrow_mut().remove(0)
        }
    }

    fn asked(answers: &[Shown]) -> (Vec<String>, bool) {
        let dialogs = Dialogs {
            answers: RefCell::new(answers.to_vec()),
            asked: RefCell::default(),
        };
        let raised = tell(&dialogs, System::Linux, "title", "gone");
        (dialogs.asked.into_inner(), raised)
    }

    #[test]
    fn the_next_tool_is_tried_only_when_one_could_not_show_the_message() {
        let one = |answers: &[Shown]| {
            let (tools, raised) = asked(answers);
            assert!(raised);
            tools
        };
        assert_eq!(one(&[Shown::Yes]), ["zenity"]);
        assert_eq!(one(&[Shown::No, Shown::Yes]), ["zenity", "kdialog"]);
        assert_eq!(one(&[Shown::Unanswered]), ["zenity"]);
        let (tools, raised) = asked(&[Shown::No, Shown::No, Shown::No]);
        assert_eq!(tools, ["zenity", "kdialog", "notify-send"]);
        assert!(!raised);
    }
}
