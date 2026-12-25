//! What the engine asks of the system for the wake lock: a port, so a test holds nothing.

use soyeht_platform::power::{self, Error, Lid, Source};
use std::path::{Path, PathBuf};

/// What the system gave when the engine asked it to hold or let go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Applied {
    pub held: bool,
    pub lid: Lid,
}

/// Where the Mac's power helper listens, and the charge at which it lets go on its own.
#[derive(Debug, Clone, Copy)]
pub struct Helper<'a> {
    pub socket: &'a Path,
    pub floor_percent: u8,
}

/// The wake lock and the power source. Both can block, so the engine uses them off the Core lock.
pub trait AwakePort: Send {
    /// Holds the lock when `hold`, lets go of it otherwise; asking for what already is changes
    /// nothing. A hold also asks `helper` to cover the lid, on the system that has one.
    fn apply(&mut self, hold: bool, helper: Helper<'_>) -> Result<Applied, Error>;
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
    /// What the last hold said of the lid. A Mac whose helper waited for the approval says so
    /// from the start of the next hold, not a minute into it.
    lid: Lid,
}

impl SystemAwake {
    /// The lock of the engine whose data is in `home`. A run of the engine that ended while it held
    /// left something to put back on some systems, which is put back now.
    pub(crate) fn new(home: &Path) -> Self {
        power::recover(home);
        Self {
            home: home.to_owned(),
            hold: None,
            lid: Lid::Uncovered,
        }
    }
}

impl AwakePort for SystemAwake {
    fn apply(&mut self, hold: bool, helper: Helper<'_>) -> Result<Applied, Error> {
        if !hold {
            // The heartbeat may have changed what the helper said since the last pass.
            if let Some(held) = self.hold.take() {
                self.lid = held.lid();
            }
            return Ok(Applied {
                held: false,
                lid: Lid::Uncovered,
            });
        }
        if self.hold.is_none() {
            self.hold = Some(power::keep_awake(REASON, &self.home)?);
        }
        let hold = self.hold.as_mut().ok_or(Error::Io)?;
        hold.cover_lid(helper.socket, helper.floor_percent, self.lid);
        self.lid = hold.lid();
        Ok(Applied {
            held: true,
            lid: self.lid,
        })
    }

    fn source(&mut self) -> Source {
        power::source()
    }
}
