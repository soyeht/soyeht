//! What the engine asks of the system for the wake lock: a port, so a test holds nothing.

use soyeht_platform::power::{self, Error, Lid, Source};
use std::path::Path;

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
#[derive(Default)]
pub(crate) struct SystemAwake {
    hold: Option<power::Hold>,
}

impl AwakePort for SystemAwake {
    fn apply(&mut self, hold: bool, helper: Helper<'_>) -> Result<Applied, Error> {
        if !hold {
            self.hold = None;
            return Ok(Applied {
                held: false,
                lid: Lid::Uncovered,
            });
        }
        if self.hold.is_none() {
            self.hold = Some(power::keep_awake(REASON)?);
        }
        let hold = self.hold.as_mut().ok_or(Error::Io)?;
        hold.cover_lid(helper.socket, helper.floor_percent);
        Ok(Applied {
            held: true,
            lid: hold.lid(),
        })
    }

    fn source(&mut self) -> Source {
        power::source()
    }
}
