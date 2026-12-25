//! The commands the seam asks the system to run, behind a trait so a test runs none.

use crate::error::{Error, Result};
use std::{
    io,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

/// How long a service-manager command may run. `launchctl bootstrap` and `systemctl enable
/// --now` wait for a program to start, which on a loaded host takes a while.
const TIMEOUT: Duration = Duration::from_secs(60);
const OUTPUT_BYTES: usize = 64 * 1024;

/// How long a message stays for the person. The runner has a deadline for every command; this
/// one is far enough that a person who was away still finds the message.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(24 * 60 * 60);

/// What became of a message for the person.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    /// The tool showed it and ended well.
    Yes,
    /// The tool is not there or could not show it: another one may.
    No,
    /// Nobody answered by the deadline and the tool was ended. The person may have seen it, so
    /// no other tool is tried.
    Unanswered,
}

fn shown(result: Result<CommandOutput>) -> Shown {
    match result {
        Ok(output) if output.success => Shown::Yes,
        Err(Error::Process(soyeht_process::Error::TimedOut { .. })) => Shown::Unanswered,
        // ignored: whatever went wrong, this tool did not show the message and another may.
        Ok(_) | Err(_) => Shown::No,
    }
}

/// What a command printed and whether it succeeded.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CommandOutput {
    pub success: bool,
    /// The exit status, absent for a command a signal ended. A tool's message is in the person's
    /// language, so what a failure means is read here.
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

/// Runs the service manager's own tool (`launchctl`, `systemctl`, `schtasks`, `powershell`).
pub trait Commands {
    /// Runs `program` with `arguments` and waits for it, within a deadline.
    fn run(&self, program: &str, arguments: &[&str]) -> Result<CommandOutput>;

    /// Runs a tool that shows the person a message, and waits until they close it: `run`'s
    /// deadline would take away a message nobody has read yet.
    fn show(&self, program: &str, arguments: &[&str]) -> Shown {
        shown(self.run(program, arguments))
    }

    /// Asks the program that runs as process `pid` to end (a stop request, or at once on
    /// Windows). A test records the id and ends nothing.
    fn terminate(&self, pid: u32) -> io::Result<()> {
        soyeht_platform::process::terminate(pid)
    }

    /// Puts right what an engine that ended while it held the wake lock left changed in the
    /// system's settings, from the record in `data` (`soyeht_platform::power::recover`): an engine
    /// that is ended by the service manager does not let go of the lock itself. A test records the
    /// call and changes nothing.
    fn put_power_back(&self, data: &std::path::Path) {
        soyeht_platform::power::recover(data);
    }

    /// The home folder the user database gives this account, which `HOME` may not be: the tools
    /// that keep settings and keys for an account (`defaults`, `security`) work on that one
    /// whatever `HOME` says. A test names one of its own.
    fn account_home(&self) -> io::Result<Option<PathBuf>> {
        soyeht_platform::user::account_home()
    }

    /// Where an AppImage that cannot be mounted unpacks itself: `TMPDIR`, else `/tmp`. A test
    /// names folders of its own.
    fn temporary_folders(&self) -> Vec<PathBuf> {
        let mut folders = vec![std::env::temp_dir()];
        if folders[0] != Path::new("/tmp") {
            folders.push(PathBuf::from("/tmp"));
        }
        folders
    }

    /// The folders the Mac's power helper of the launchd label `label` writes, all root's. A test
    /// names folders of its own.
    fn power_helper_folders(&self, label: &str) -> Vec<PathBuf> {
        soyeht_platform::power::helper::folders(label).to_vec()
    }

    /// Waits before a command is tried again. A test waits for nothing.
    fn pause(&self, duration: Duration) {
        std::thread::sleep(duration);
    }
}

/// Runs the commands for real, through the engine's bounded runner (ADR 0079).
pub struct Real;

impl Commands for Real {
    fn run(&self, program: &str, arguments: &[&str]) -> Result<CommandOutput> {
        within(TIMEOUT, program, arguments)
    }

    fn show(&self, program: &str, arguments: &[&str]) -> Shown {
        shown(within(ANSWER_TIMEOUT, program, arguments))
    }
}

fn within(deadline: Duration, program: &str, arguments: &[&str]) -> Result<CommandOutput> {
    let mut command = Command::new(program);
    command.args(arguments);
    let limits = soyeht_process::Limits::new(deadline, OUTPUT_BYTES);
    let output = soyeht_process::run(command, limits).map_err(Error::from)?;
    Ok(CommandOutput {
        success: output.success(),
        code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: output.stderr_text(),
    })
}

/// Runs a command that must succeed; `step` names it in the error.
pub(crate) fn require(
    commands: &impl Commands,
    step: &'static str,
    program: &str,
    arguments: &[&str],
) -> Result<CommandOutput> {
    let output = commands.run(program, arguments)?;
    if output.success {
        Ok(output)
    } else {
        Err(Error::Failed {
            step,
            detail: output.stderr,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_nobody_answered_is_not_shown_by_a_second_tool() {
        let timed_out = Error::from(soyeht_process::Error::TimedOut {
            program: "zenity".into(),
            after: ANSWER_TIMEOUT,
        });
        assert_eq!(shown(Err(timed_out)), Shown::Unanswered);
        assert_eq!(shown(Ok(fake::ok(""))), Shown::Yes);
        assert_eq!(shown(Ok(fake::no())), Shown::No);
        assert_eq!(shown(Err(Error::Environment("a tool"))), Shown::No);
    }
}

/// A recording stand-in for the system, which answers from a script.
#[cfg(test)]
pub(crate) mod fake {
    use super::*;
    use std::cell::RefCell;

    type Answer = Box<dyn Fn(&[&str]) -> CommandOutput>;

    /// Records every command and answers each by looking at its program and arguments.
    #[derive(Default)]
    pub(crate) struct Recorder {
        pub(crate) calls: RefCell<Vec<Vec<String>>>,
        /// The waits asked for, in order; none of them took any time.
        pub(crate) pauses: RefCell<Vec<Duration>>,
        answer: Option<Answer>,
        /// Commands (as one line) that print more than the budget allows.
        too_large: Vec<String>,
        /// The process ids asked to end, in order.
        pub(crate) terminated: RefCell<Vec<u32>>,
        /// The data directories the power settings were put back for, in order.
        pub(crate) power_put_back: RefCell<Vec<std::path::PathBuf>>,
        /// For each of those, whether the engine's singleton lock was held meanwhile.
        pub(crate) power_locked: RefCell<Vec<bool>>,
        /// The account's home folder, as the user database would give it.
        account: Option<PathBuf>,
        /// What a program that is asked to end does: a test drops the lock it holds.
        on_terminate: Option<Box<dyn Fn(u32)>>,
        /// The first request to end a program is refused with this error.
        refuse_first: std::cell::Cell<Option<io::ErrorKind>>,
    }

    pub(crate) fn ok(stdout: &str) -> CommandOutput {
        CommandOutput {
            success: true,
            code: Some(0),
            stdout: stdout.to_owned(),
            stderr: String::new(),
        }
    }

    pub(crate) fn no() -> CommandOutput {
        CommandOutput::default()
    }

    /// What `systemctl is-enabled` or `is-active` says of a unit that is not: its state, and a
    /// failure.
    pub(crate) fn state(word: &str) -> CommandOutput {
        CommandOutput {
            stdout: format!("{word}\n"),
            ..CommandOutput::default()
        }
    }

    impl Recorder {
        pub(crate) fn answering(answer: impl Fn(&[&str]) -> CommandOutput + 'static) -> Self {
            Self {
                calls: RefCell::default(),
                pauses: RefCell::default(),
                answer: Some(Box::new(answer)),
                too_large: Vec::new(),
                terminated: RefCell::default(),
                power_put_back: RefCell::default(),
                power_locked: RefCell::default(),
                account: None,
                on_terminate: None,
                refuse_first: std::cell::Cell::default(),
            }
        }

        /// The user database names `home` for this account.
        pub(crate) fn with_account(mut self, home: &std::path::Path) -> Self {
            self.account = Some(home.to_owned());
            self
        }

        /// The system refuses the first request to end a program, as it does for a process of
        /// another account.
        pub(crate) fn refusing_the_first_end(self, kind: io::ErrorKind) -> Self {
            self.refuse_first.set(Some(kind));
            self
        }

        /// A program that is asked to end runs `ending`, with its process id, as it would stop.
        pub(crate) fn ending_programs_with(mut self, ending: impl Fn(u32) + 'static) -> Self {
            self.on_terminate = Some(Box::new(ending));
            self
        }

        /// The command that reads exactly `line` is ended by the runner for printing too much.
        pub(crate) fn printing_too_much(mut self, line: &str) -> Self {
            self.too_large.push(line.to_owned());
            self
        }

        /// Every command as one line, `program argument ...`.
        pub(crate) fn lines(&self) -> Vec<String> {
            self.calls
                .borrow()
                .iter()
                .map(|call| call.join(" "))
                .collect()
        }
    }

    impl Commands for Recorder {
        fn terminate(&self, pid: u32) -> io::Result<()> {
            self.terminated.borrow_mut().push(pid);
            if let Some(kind) = self.refuse_first.take() {
                return Err(kind.into());
            }
            if let Some(ending) = &self.on_terminate {
                ending(pid);
            }
            Ok(())
        }

        fn put_power_back(&self, data: &std::path::Path) {
            // Whether the engine's lock was held by the caller while this ran.
            let locked =
                soyeht_platform::fs::singleton_held(data, soyeht_platform::fs::ENGINE_LOCK)
                    .unwrap_or(false);
            self.power_put_back.borrow_mut().push(data.to_owned());
            self.power_locked.borrow_mut().push(locked);
        }

        fn account_home(&self) -> io::Result<Option<PathBuf>> {
            Ok(self.account.clone())
        }

        fn pause(&self, duration: Duration) {
            self.pauses.borrow_mut().push(duration);
        }

        fn run(&self, program: &str, arguments: &[&str]) -> Result<CommandOutput> {
            let mut call = vec![program.to_owned()];
            call.extend(arguments.iter().map(|argument| (*argument).to_owned()));
            self.calls.borrow_mut().push(call);
            let mut whole = vec![program];
            whole.extend_from_slice(arguments);
            if self.too_large.contains(&whole.join(" ")) {
                return Err(Error::Process(soyeht_process::Error::OutputTooLarge {
                    program: program.to_owned(),
                }));
            }
            Ok(self
                .answer
                .as_ref()
                .map_or_else(|| ok(""), |answer| answer(&whole)))
        }
    }
}
