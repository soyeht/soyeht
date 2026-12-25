//! The conversation between the engine and the power helper of a Mac (ADR 0193, "The helper").
//!
//! The helper (`soyeht-powerd`) is a launchd daemon that runs as root and sets the system's
//! sleep-disabled flag, which is what keeps a laptop running with its lid closed. It speaks to
//! one program at a time, over a Unix socket, in lines of at most [`MAX_LINE`] bytes:
//!
//! | The engine says | Meaning |
//! | --- | --- |
//! | `hold <floor>` | Keep the computer awake, and let go at `floor` percent of a battery. Said again every [`HEARTBEAT`]: it is the heartbeat, and a helper that hears nothing for [`SILENCE`] lets go. |
//! | `release` | Let go now. |
//! | `remove` | The app is being uninstalled: let go, whoever holds, and delete the helper's own folders. |
//!
//! | The helper says | Meaning |
//! | --- | --- |
//! | `held` | The flag is on. |
//! | `lifted battery` | The flag is off: the battery is at the floor. |
//! | `lifted thermal` | The flag is off: the machine reports serious heat. |
//! | `released` | The flag is off, because the engine asked. |
//! | `removed` | The flag is off and the folders are deleted; the socket's goes when the helper ends. |
//! | `busy` | Another connection holds. |
//! | `error` | The request was malformed, or the system refused. |
//!
//! This module is the one place that spells the lines; the helper and the engine both use it, and
//! it holds no system call, so the rules are tested everywhere.

use std::{path::PathBuf, time::Duration};

/// The longest line either side sends or reads, newline included.
pub const MAX_LINE: usize = 32;
/// How often the engine says `hold` again.
pub const HEARTBEAT: Duration = Duration::from_secs(5);
/// How long the helper waits for a line before it lets go and closes the connection.
pub const SILENCE: Duration = Duration::from_secs(20);
/// The argument that has the engine say `remove` and do nothing else: the uninstall runs it, since
/// the helper answers only the engine.
pub const REMOVE_ARGUMENT: &str = "--remove-power-helper";

/// What the engine asks of the helper.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    /// Hold, and let go at this charge (0 to 100).
    Hold { floor_percent: u8 },
    /// Let go.
    Release,
    /// Let go and delete the helper's folders: the app is being uninstalled.
    Remove,
}

/// Why the helper let the flag go while the engine still holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lifted {
    Battery,
    Thermal,
}

/// What the helper answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reply {
    Held,
    Lifted(Lifted),
    Released,
    Removed,
    Busy,
    Error,
}

impl Request {
    /// The line, with its newline.
    pub fn line(self) -> String {
        match self {
            Self::Hold { floor_percent } => format!("hold {floor_percent}\n"),
            Self::Release => "release\n".to_owned(),
            Self::Remove => "remove\n".to_owned(),
        }
    }

    /// Reads one line (the newline already taken off). Anything that is not exactly a request
    /// is `None`, and the helper closes the connection on it.
    pub fn parse(line: &str) -> Option<Self> {
        match line {
            "release" => return Some(Self::Release),
            "remove" => return Some(Self::Remove),
            _ => {}
        }
        let digits = line.strip_prefix("hold ")?;
        if digits.is_empty()
            || digits.len() > 3
            || !digits.bytes().all(|byte| byte.is_ascii_digit())
        {
            return None;
        }
        let floor_percent = digits
            .parse::<u8>()
            .ok()
            .filter(|percent| *percent <= 100)?;
        Some(Self::Hold { floor_percent })
    }
}

impl Reply {
    /// The line, with its newline.
    pub fn line(self) -> &'static str {
        match self {
            Self::Held => "held\n",
            Self::Lifted(Lifted::Battery) => "lifted battery\n",
            Self::Lifted(Lifted::Thermal) => "lifted thermal\n",
            Self::Released => "released\n",
            Self::Removed => "removed\n",
            Self::Busy => "busy\n",
            Self::Error => "error\n",
        }
    }

    /// Reads one line (the newline already taken off).
    pub fn parse(line: &str) -> Option<Self> {
        Some(match line {
            "held" => Self::Held,
            "lifted battery" => Self::Lifted(Lifted::Battery),
            "lifted thermal" => Self::Lifted(Lifted::Thermal),
            "released" => Self::Released,
            "removed" => Self::Removed,
            "busy" => Self::Busy,
            "error" => Self::Error,
            _ => return None,
        })
    }
}

/// The folder only root can write, where the helper of the launchd label `label` keeps its socket.
pub fn socket_directory(label: &str) -> PathBuf {
    PathBuf::from("/var/run").join(label)
}

/// The helper's socket.
pub fn socket_path(label: &str) -> PathBuf {
    socket_directory(label).join("power.sock")
}

/// The folder of the helper's marker, which outlives a restart of the computer, as the flag does.
pub fn marker_directory(label: &str) -> PathBuf {
    PathBuf::from("/var/db").join(label)
}

/// The folder of the helper's log.
pub fn log_directory(label: &str) -> PathBuf {
    PathBuf::from("/var/log").join(label)
}

/// Every folder the helper writes on the computer, all root's. An uninstall removes them.
pub fn folders(label: &str) -> [PathBuf; 3] {
    [
        socket_directory(label),
        marker_directory(label),
        log_directory(label),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_round_trips_through_its_line() {
        for request in [
            Request::Hold { floor_percent: 0 },
            Request::Hold { floor_percent: 20 },
            Request::Hold { floor_percent: 100 },
            Request::Release,
            Request::Remove,
        ] {
            let line = request.line();
            assert!(line.len() <= MAX_LINE);
            assert_eq!(Request::parse(line.trim_end_matches('\n')), Some(request));
        }
    }

    #[test]
    fn a_reply_round_trips_through_its_line() {
        for reply in [
            Reply::Held,
            Reply::Lifted(Lifted::Battery),
            Reply::Lifted(Lifted::Thermal),
            Reply::Released,
            Reply::Removed,
            Reply::Busy,
            Reply::Error,
        ] {
            let line = reply.line();
            assert!(line.len() <= MAX_LINE);
            assert_eq!(Reply::parse(line.trim_end_matches('\n')), Some(reply));
        }
    }

    #[test]
    fn anything_that_is_not_exactly_a_request_is_refused() {
        for line in [
            "",
            "hold",
            "hold ",
            "hold 101",
            "hold 1000",
            "hold -1",
            "hold +5",
            "hold 5 ",
            " hold 5",
            "Hold 5",
            "hold 0x10",
            "hold 05a",
            "release now",
            "remove all",
            "Remove",
            "Release",
            "beat",
            "hold 20\r",
            "hold \u{661}",
        ] {
            assert_eq!(Request::parse(line), None, "{line:?}");
        }
    }

    #[test]
    fn a_floor_with_leading_zeros_is_still_a_number_under_the_bound() {
        assert_eq!(
            Request::parse("hold 007"),
            Some(Request::Hold { floor_percent: 7 })
        );
    }

    #[test]
    fn the_socket_is_below_a_folder_named_after_the_label() {
        assert_eq!(
            socket_path("example.next.powerd"),
            PathBuf::from("/var/run/example.next.powerd/power.sock")
        );
        assert_eq!(
            folders("example.next.powerd"),
            ["/var/run", "/var/db", "/var/log"]
                .map(|parent| PathBuf::from(parent).join("example.next.powerd"))
        );
    }
}
