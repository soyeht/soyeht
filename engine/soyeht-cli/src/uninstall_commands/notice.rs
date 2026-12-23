//! A message for a person from a program with no window and no terminal: the system's own alert
//! on a Mac and on Windows, whichever dialog tool the session has on Linux.

use soyeht_service::{Commands, Shown, System};

/// What a message is about, which says how the system draws it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tone {
    Done,
    Problem,
}

/// Shows `text` under `title` until the person closes it, and says whether a message was raised.
/// A system that can show nothing is left with the log.
pub(super) fn tell(
    commands: &impl Commands,
    system: System,
    tone: Tone,
    title: &str,
    text: &str,
) -> bool {
    let done = tone == Tone::Done;
    let programs: Vec<(&str, Vec<String>)> = match system {
        System::Macos => {
            // The words go as arguments, never as script text.
            let alert = if done {
                "display alert (item 1 of argv) message (item 2 of argv)"
            } else {
                "display alert (item 1 of argv) message (item 2 of argv) as warning"
            };
            let script = ["on run argv", alert, "end run"];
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
                    if done { "--info" } else { "--error" }.to_owned(),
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
                    if done { "--msgbox" } else { "--error" }.to_owned(),
                    text.to_owned(),
                ],
            ),
            // Returns once the notification is queued: nothing says it was read.
            ("notify-send", vec![title.to_owned(), text.to_owned()]),
        ],
        System::Windows => {
            if done {
                soyeht_platform::dialog::information(title, text);
            } else {
                soyeht_platform::dialog::error(title, text);
            }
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
        let raised = tell(&dialogs, System::Linux, Tone::Problem, "title", "gone");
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

    /// News that is not a failure is not drawn as one.
    #[test]
    fn a_done_message_asks_for_no_error_mark() {
        let arguments = RefCell::new(Vec::new());
        struct Words<'a>(&'a RefCell<Vec<String>>);
        impl Commands for Words<'_> {
            fn run(&self, _: &str, _: &[&str]) -> soyeht_service::Result<CommandOutput> {
                panic!("a message has no deadline of a command")
            }
            fn show(&self, _: &str, arguments: &[&str]) -> Shown {
                *self.0.borrow_mut() = arguments.iter().map(|one| (*one).to_owned()).collect();
                Shown::Yes
            }
        }
        for (system, tone, asked, refused) in [
            (System::Linux, Tone::Done, "--info", "--error"),
            (System::Linux, Tone::Problem, "--error", "--info"),
        ] {
            tell(&Words(&arguments), system, tone, "title", "news");
            let said = arguments.borrow().join(" ");
            assert!(said.contains(asked) && !said.contains(refused), "{said}");
        }
        tell(
            &Words(&arguments),
            System::Macos,
            Tone::Done,
            "title",
            "news",
        );
        assert!(!arguments.borrow().join(" ").contains("as warning"));
    }
}
