//! The systemd user manager, which a desktop session tells its variables
//! (`systemctl --user import-environment`), and which gives them to the programs it starts.

use super::Answer;
use soyeht_platform::log::{self, Failure as _, streak::Streak};
use soyeht_process::Limits;
use std::{
    ffi::OsString,
    os::unix::ffi::OsStringExt as _,
    process::Command,
    time::{Duration, Instant},
};

/// The question reads one local socket; a manager that takes longer is stuck, and the terminal
/// starts without its answer. `systemctl` is the one on the supervisor's own `PATH`.
const LIMITS: Limits = Limits::new(Duration::from_secs(1), 256 * 1024);
/// How long an answer, or the lack of one, stands: a workspace that opens many terminals asks once.
const KEEP: Duration = Duration::from_secs(10);

pub(super) struct Manager {
    asked: Option<Instant>,
    answer: Answer,
    /// A system without a user manager fails every time: said once.
    failures: Streak,
}

impl Default for Manager {
    fn default() -> Self {
        Self {
            asked: None,
            answer: Answer::new(),
            failures: Streak::once(),
        }
    }
}

impl Manager {
    /// What the manager says now, or said a moment ago; nothing when it does not answer, or when
    /// this system has none.
    pub(super) fn answer(&mut self) -> &Answer {
        if self.is_due(Instant::now()) {
            let said = ask();
            self.keep(said, Instant::now());
        }
        &self.answer
    }

    fn is_due(&self, now: Instant) -> bool {
        self.asked
            .is_none_or(|asked| now.duration_since(asked) >= KEEP)
    }

    fn keep(&mut self, said: Result<Answer, String>, now: Instant) {
        self.answer = match said {
            Ok(answer) => {
                if self.failures.succeed().is_some() {
                    log::event("ptyd.session_environment_known", &[]);
                }
                answer
            }
            Err(kind) => {
                if self.failures.fail(&kind) {
                    log::event("ptyd.session_environment_unknown", &[("kind", &kind)]);
                }
                Answer::new()
            }
        };
        self.asked = Some(now);
    }
}

/// Asks the manager. A failure is its bounded kind, never the text.
fn ask() -> Result<Answer, String> {
    let mut command = Command::new("systemctl");
    command.args(["--user", "show-environment"]);
    let output = soyeht_process::run(command, LIMITS).map_err(|error| error.failure_kind())?;
    if output.success() {
        Ok(parse(&output.stdout))
    } else {
        Err("refused".to_owned())
    }
}

/// The variables `show-environment` prints, one `NAME=value` a line: a newline in a value is
/// escaped. A value it could not quote, or a line that is not one, is left out; of a name said
/// twice the last stands, as in a shell that reads the text.
fn parse(printed: &[u8]) -> Answer {
    printed
        .split(|byte| *byte == b'\n')
        .filter_map(|line| {
            let equals = line.iter().position(|byte| *byte == b'=')?;
            // ignored: a name that is not text is none of the listed ones
            let name = String::from_utf8(line[..equals].to_vec()).ok()?;
            Some((name, OsString::from_vec(unquote(&line[equals + 1..])?)))
        })
        .collect()
}

/// A value as systemd prints it: as it is, or, when a shell would read something in it, as
/// `$'...'` with the escapes of C (systemctl(1); `shell_maybe_quote` in its source).
fn unquote(value: &[u8]) -> Option<Vec<u8>> {
    let Some(quoted) = value.strip_prefix(b"$'") else {
        return Some(value.to_vec());
    };
    let mut rest = quoted.strip_suffix(b"'")?.iter().copied();
    let mut plain = Vec::new();
    while let Some(byte) = rest.next() {
        plain.push(match byte {
            b'\\' => match rest.next()? {
                b'a' => 0x07,
                b'b' => 0x08,
                b'f' => 0x0c,
                b'n' => b'\n',
                b'r' => b'\r',
                b't' => b'\t',
                b'v' => 0x0b,
                // The other bytes are three octal digits.
                high @ b'0'..=b'3' => {
                    let digits = [high, rest.next()?, rest.next()?];
                    // ignored: digits that are not octal are no value systemd prints
                    let text = std::str::from_utf8(&digits).ok()?;
                    // No variable can hold a NUL, and one in the list would fail the spawn.
                    u8::from_str_radix(text, 8).ok().filter(|byte| *byte != 0)?
                }
                literal => literal,
            },
            other => other,
        });
    }
    Some(plain)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_printed_variables_are_read_with_their_quoting_undone() {
        let printed = br"XDG_RUNTIME_DIR=/run/user/1000
DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1000/bus
XDG_DATA_DIRS=$'/home/ana/it\'s here:/usr/share'
ODD=$'tab\there \303\241 \\'
EMPTY=
LATIN=$'caf\351'
TWICE=first
TWICE=last
LINES=$'a\nSSH_AUTH_SOCK=/x'
BROKEN=$'no end
CUT=$'\30'
NUL=$'\000'
not a variable
";
        let expected = [
            ("XDG_RUNTIME_DIR", "/run/user/1000"),
            ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/run/user/1000/bus"),
            ("XDG_DATA_DIRS", "/home/ana/it's here:/usr/share"),
            ("ODD", "tab\there á \\"),
            ("EMPTY", ""),
            ("TWICE", "last"),
            ("LINES", "a\nSSH_AUTH_SOCK=/x"),
        ];
        let mut expected: Answer = expected
            .iter()
            .map(|(name, value)| ((*name).to_owned(), OsString::from(value)))
            .collect();
        expected.insert("LATIN".into(), OsString::from_vec(b"caf\xe9".to_vec()));
        assert_eq!(parse(printed), expected);
    }

    #[test]
    fn a_manager_that_gave_no_answer_is_not_asked_again_at_once() {
        let mut manager = Manager::default();
        let asked = Instant::now();
        assert!(manager.is_due(asked));
        manager.keep(Err("timed_out".into()), asked);
        assert!(!manager.is_due(asked + KEEP - Duration::from_millis(1)));
        assert!(manager.is_due(asked + KEEP));
    }
}
