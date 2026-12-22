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
/// starts without its answer.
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
        if self.asked.is_none_or(|asked| asked.elapsed() >= KEEP) {
            self.answer = match ask() {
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
            self.asked = Some(Instant::now());
        }
        &self.answer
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

/// The variables `show-environment` prints, one `NAME=value` a line. A value it could not quote,
/// or a line that is not one, is left out.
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
/// `$'...'` with the escapes of C.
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
                    u8::from_str_radix(text, 8).ok()?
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
BROKEN=$'no end
CUT=$'\30'
not a variable
";
        let expected = [
            ("XDG_RUNTIME_DIR", "/run/user/1000"),
            ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/run/user/1000/bus"),
            ("XDG_DATA_DIRS", "/home/ana/it's here:/usr/share"),
            ("ODD", "tab\there á \\"),
            ("EMPTY", ""),
        ];
        let expected: Answer = expected
            .iter()
            .map(|(name, value)| ((*name).to_owned(), OsString::from(value)))
            .collect();
        assert_eq!(parse(printed), expected);
    }
}
