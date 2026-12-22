//! What the engine asks of the system for the wake lock: a port, so a test holds nothing.

use soyeht_platform::power::{self, Error, Source};
use std::path::{Path, PathBuf};

/// What the system gave when the engine asked it to hold or let go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Applied {
    pub held: bool,
    pub lid_covered: bool,
}

/// The wake lock and the power source. Both can block, so the engine uses them off the Core lock.
pub trait AwakePort: Send {
    /// Holds the lock when `hold`, lets go of it otherwise; asking for what already is changes
    /// nothing.
    fn apply(&mut self, hold: bool) -> Result<Applied, Error>;
    /// Where the computer gets its power.
    fn source(&mut self) -> Source;
}

/// What the lock is called where the system shows who keeps it awake.
const REASON: &str = "Soyeht is keeping this computer awake for its agents";

/// The system's lock, which is let go when this is dropped.
pub(crate) struct SystemAwake {
    /// The engine's data directory, where a system that changes a setting while it holds keeps what
    /// it must put back.
    home: PathBuf,
    hold: Option<power::Hold>,
}

impl SystemAwake {
    /// The lock of the engine whose data is in `home`. A run of the engine that ended while it held
    /// left something to put back on some systems, which is put back now.
    pub(crate) fn new(home: &Path) -> Self {
        power::recover(home);
        Self {
            home: home.to_owned(),
            hold: None,
        }
    }
}

impl AwakePort for SystemAwake {
    fn apply(&mut self, hold: bool) -> Result<Applied, Error> {
        if !hold {
            self.hold = None;
            return Ok(Applied {
                held: false,
                lid_covered: false,
            });
        }
        if self.hold.is_none() {
            self.hold = Some(power::keep_awake(REASON, &self.home)?);
        }
        Ok(Applied {
            held: true,
            lid_covered: self.hold.as_ref().is_some_and(power::Hold::lid_covered),
        })
    }

    fn source(&mut self) -> Source {
        power::source()
    }
}
