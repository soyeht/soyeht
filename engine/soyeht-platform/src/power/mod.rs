//! Keeping the computer awake while agents work (ADR 0193, contract 27).
//!
//! [`keep_awake`] asks the system not to go to sleep for lack of activity and returns a [`Hold`]:
//! the system may sleep again once the hold is dropped, and when the process ends for any reason,
//! because every system ends what a process asked of it when the process is gone. The screen is
//! left alone on every system: it can still dim and turn off.
//!
//! | System | What is asked |
//! | --- | --- |
//! | macOS | an IOKit assertion of the type `PreventUserIdleSystemSleep` |
//! | Windows | `SetThreadExecutionState(ES_CONTINUOUS \| ES_SYSTEM_REQUIRED)`, held by a thread of its own |
//! | Linux | systemd-logind inhibitor locks, `sleep:idle` and `handle-lid-switch`, held as open files |
//!
//! None of them needs administrator rights, and none changes a setting of the system. Closing the
//! lid of a laptop is not stopped by the first two (the system documents that it still sleeps);
//! [`Hold::lid_covered`] says whether the system that was asked also ignores the lid.
//!
//! [`source`] says whether the computer runs on a battery and how full it is, which the engine
//! uses to let the computer sleep again when the battery is low.
//!
//! The call can block (a lock on the system bus, the thread that holds a Windows state), so a
//! caller that holds a lock of its own makes it off that lock.

use crate::log::Failure;
use std::path::Path;

#[cfg(any(windows, test))]
mod lid;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod other;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
use linux as system;
#[cfg(target_os = "macos")]
use macos as system;
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
use other as system;
#[cfg(windows)]
use windows as system;

/// Why the computer could not be kept awake. The label is the whole message: a log line carries
/// the kind and nothing the system said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// This system has no way to ask, and never will.
    Unsupported,
    /// The service that holds the request is not there (no system bus, no login manager).
    Unavailable,
    /// The system answered and said no.
    Refused,
    /// Talking to the system failed on the way.
    Io,
}

impl Failure for Error {
    fn failure_kind(&self) -> String {
        match self {
            Self::Unsupported => "unsupported",
            Self::Unavailable => "unavailable",
            Self::Refused => "refused",
            Self::Io => "io",
        }
        .to_owned()
    }
}

/// The computer is kept awake for as long as this value lives.
#[derive(Debug)]
pub struct Hold {
    // Released on drop.
    _system: system::Hold,
    lid_covered: bool,
}

impl Hold {
    /// Whether closing the lid of a laptop is covered too. It is only on a system that was asked
    /// to ignore the lid and agreed (Linux); on the others the system may still sleep for it.
    pub fn lid_covered(&self) -> bool {
        self.lid_covered
    }
}

/// Where the computer gets its power now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Source {
    /// Whether the computer runs on a battery, with no mains power. A computer with no battery
    /// never does.
    pub on_battery: bool,
    /// The charge, 0 to 100, when there is a battery and the system says how full it is.
    pub percent: Option<u8>,
}

impl Source {
    /// Mains power, or a computer with no battery.
    pub const MAINS: Self = Self {
        on_battery: false,
        percent: None,
    };
}

/// Reads the power source from the system. It looks at a few small files or system tables and
/// does not wait on anything, but it is still a system call: a caller that holds a lock of its
/// own reads it off that lock.
pub fn source() -> Source {
    system::source()
}

/// Puts right what a run that ended while it held left changed, from the record in `home`. It is
/// called when the engine starts, and does nothing on a system that changes nothing.
pub fn recover(home: &Path) {
    system::recover(home);
}

/// Asks the system not to sleep for lack of activity, naming `reason` where the system shows what
/// keeps it awake. It may block for a moment.
///
/// `home` is the folder where a system that changes a setting of its own while it holds keeps what
/// it must put back, which only Windows does (the lid action of the power plan); the engine's data
/// directory.
pub fn keep_awake(reason: &str, home: &Path) -> Result<Hold, Error> {
    let (held, lid_covered) = system::acquire(reason, home)?;
    Ok(Hold {
        _system: held,
        lid_covered,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_has_its_own_label() {
        let labels: Vec<String> = [
            Error::Unsupported,
            Error::Unavailable,
            Error::Refused,
            Error::Io,
        ]
        .iter()
        .map(Failure::failure_kind)
        .collect();
        let mut sorted = labels.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), labels.len());
    }
}
