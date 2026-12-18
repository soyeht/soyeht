//! `SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED)`: the system does not idle sleep,
//! and the display is left to turn off (no `ES_DISPLAY_REQUIRED`). The state belongs to the thread
//! that set it, so a thread of its own sets it and waits, and clears it when the hold is dropped.
//! It also clears when the process ends.
//!
//! The system still sleeps when the person closes the lid or presses the power button, as the
//! documentation of the call says: that is the lid action of the power plan, which this does not
//! change. A computer in Modern Standby goes to its low-power state on its own terms as well.

use super::Error;
use std::{
    sync::mpsc,
    thread::{self, JoinHandle},
};
use windows_sys::Win32::System::Power::{
    ES_CONTINUOUS, ES_SYSTEM_REQUIRED, GetSystemPowerStatus, SYSTEM_POWER_STATUS,
    SetThreadExecutionState,
};

/// `ACLineStatus`: the computer is not on mains power.
const OFFLINE: u8 = 0;
/// `BatteryFlag`: there is no system battery.
const NO_BATTERY: u8 = 128;
/// `BatteryFlag` when the status of the battery is not known.
const UNKNOWN_FLAG: u8 = 255;
/// `BatteryLifePercent` when the charge is not known (anything over 100 reads as unknown).
#[cfg(test)]
const UNKNOWN_PERCENT: u8 = 255;

#[derive(Debug)]
pub(super) struct Hold {
    stop: Option<mpsc::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

pub(super) fn acquire(_reason: &str) -> Result<(Hold, bool), Error> {
    let (ready, learned) = mpsc::channel();
    let (stop, stopped) = mpsc::channel::<()>();
    let thread = thread::Builder::new()
        .name("soyeht-keep-awake".into())
        .spawn(move || {
            // SAFETY: the call takes flags and no pointer.
            let previous = unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
            // ignored: a caller that gave up has nothing to hear
            let _ = ready.send(previous != 0);
            if previous == 0 {
                return;
            }
            // Ends when `stop` sends or is dropped.
            // ignored: either way the wait is over
            let _ = stopped.recv();
            // SAFETY: as above; this clears what this thread set.
            unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
        })
        .map_err(|_| Error::Io)?;
    match learned.recv() {
        Ok(true) => Ok((
            Hold {
                stop: Some(stop),
                thread: Some(thread),
            },
            false,
        )),
        Ok(false) => {
            join(thread);
            Err(Error::Refused)
        }
        // ignored: a thread that ended without answering is `Error::Io`, whatever ended it
        Err(_) => {
            join(thread);
            Err(Error::Io)
        }
    }
}

/// The reading a `GetSystemPowerStatus` answer means.
fn read(status: &SYSTEM_POWER_STATUS) -> super::Source {
    let has_battery = status.BatteryFlag & NO_BATTERY == 0 && status.BatteryFlag != UNKNOWN_FLAG;
    super::Source {
        on_battery: has_battery && status.ACLineStatus == OFFLINE,
        percent: (has_battery && status.BatteryLifePercent <= 100)
            .then_some(status.BatteryLifePercent),
    }
}

pub(super) fn source() -> super::Source {
    let mut status = SYSTEM_POWER_STATUS {
        ACLineStatus: 0,
        BatteryFlag: 0,
        BatteryLifePercent: 0,
        SystemStatusFlag: 0,
        BatteryLifeTime: 0,
        BatteryFullLifeTime: 0,
    };
    // SAFETY: `status` is a live `SYSTEM_POWER_STATUS` for the call to fill in.
    if unsafe { GetSystemPowerStatus(&raw mut status) } == 0 {
        return super::Source::MAINS;
    }
    read(&status)
}

fn join(thread: JoinHandle<()>) {
    // ignored: a thread that panicked has no state left to clear
    let _ = thread.join();
}

impl Drop for Hold {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(thread) = self.thread.take() {
            join(thread);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Source, keep_awake};
    use super::*;

    fn status(line: u8, flag: u8, percent: u8) -> SYSTEM_POWER_STATUS {
        SYSTEM_POWER_STATUS {
            ACLineStatus: line,
            BatteryFlag: flag,
            BatteryLifePercent: percent,
            SystemStatusFlag: 0,
            BatteryLifeTime: 0,
            BatteryFullLifeTime: 0,
        }
    }

    #[test]
    fn the_status_says_whether_the_battery_is_in_use() {
        assert_eq!(
            read(&status(0, 1, 42)),
            Source {
                on_battery: true,
                percent: Some(42)
            }
        );
        assert_eq!(
            read(&status(1, 8, 42)),
            Source {
                on_battery: false,
                percent: Some(42)
            }
        );
        // No battery at all, or a charge that is not known.
        assert_eq!(read(&status(1, NO_BATTERY, UNKNOWN_PERCENT)), Source::MAINS);
        assert_eq!(read(&status(0, 1, UNKNOWN_PERCENT)).percent, None);
    }

    #[test]
    fn a_hold_is_made_and_released() {
        let hold = keep_awake("Soyeht platform test").unwrap();
        assert_eq!(hold.lid(), super::super::Lid::Uncovered);
        drop(hold);
        drop(keep_awake("again").unwrap());
    }
}
