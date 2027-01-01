//! When the sleep-disabled flag is on, and who clears it (ADR 0193, "The helper (macOS)").
//!
//! The rules, with no system call behind them, so they are tested without root:
//!
//! - One connection holds at a time. A second one is told `busy`.
//! - The flag is set only while a connection holds, and cleared when it releases, when it closes
//!   (the engine stopped or crashed), when it falls silent, when the battery is at the floor it
//!   gave, when the machine reports serious heat, and when the helper ends.
//! - **The marker.** The helper clears only a flag it set. Before it sets the flag it writes a
//!   marker file, and it clears the flag only while the marker exists. A flag that was already on
//!   when the engine asked was set by the person (`pmset disablesleep 1`), and stays on. When the
//!   helper starts and finds its marker, it crashed or was killed while it held, and it clears
//!   the flag it left.
//! - `remove` (the app is being uninstalled) lets go whoever holds and then deletes the helper's
//!   folders; a flag that cannot be cleared keeps them all.
//! - Even when the engine's floor is lower, the helper lets go at [`LAST_RESORT_FLOOR`], in case
//!   the engine hangs.

use soyeht_platform::{
    log,
    power::{
        Source,
        helper::{Lifted, Reply},
    },
};
use std::io;

/// The charge at which the helper lets go whatever the engine asked for.
pub const LAST_RESORT_FLOOR: u8 = 5;

/// The system's sleep-disabled flag.
pub trait Flag: Send {
    fn is_on(&mut self) -> io::Result<bool>;
    fn set(&mut self, on: bool) -> io::Result<()>;
}

/// The file that says the helper set the flag.
pub trait Marker: Send {
    fn exists(&self) -> bool;
    fn write(&mut self) -> io::Result<()>;
    fn remove(&mut self) -> io::Result<()>;
}

/// The helper's folders that a `remove` deletes while it runs.
pub trait Folders: Send {
    fn remove(&mut self) -> io::Result<()>;
    /// Puts back what `remove` took that a helper that goes on holding needs.
    fn restore(&mut self);
}

/// What the machine says now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Readings {
    pub source: Source,
    /// The system reports a thermal state of serious or worse.
    pub thermal_serious: bool,
}

struct Holder {
    connection: u64,
    floor_percent: u8,
}

pub struct Controller {
    flag: Box<dyn Flag>,
    marker: Box<dyn Marker>,
    folders: Box<dyn Folders>,
    holder: Option<Holder>,
    /// Set by a `remove` and unset by a later `hold`: the socket's folder goes with the helper.
    removed: bool,
    /// Set when the helper ends: a `hold` that a connection thread still delivers after that
    /// must not turn the flag on again just before the process exits.
    stopped: bool,
}

impl Controller {
    pub fn new(flag: Box<dyn Flag>, marker: Box<dyn Marker>, folders: Box<dyn Folders>) -> Self {
        Self {
            flag,
            marker,
            folders,
            holder: None,
            removed: false,
            stopped: false,
        }
    }

    /// At the start of the helper: clears a flag a crashed run left on. Nothing else is touched.
    pub fn recover(&mut self) {
        if self.marker.exists() {
            log::event("powerd.recovering", &[]);
            self.clear();
        }
    }

    /// `hold <floor>` from `connection`: takes the hold (or keeps it) and applies the readings.
    pub fn hold(&mut self, connection: u64, floor_percent: u8, readings: Readings) -> Reply {
        if self.stopped {
            return Reply::Error;
        }
        if self
            .holder
            .as_ref()
            .is_some_and(|holder| holder.connection != connection)
        {
            return Reply::Busy;
        }
        // The app was not uninstalled after all, or was installed again.
        if std::mem::take(&mut self.removed) {
            self.folders.restore();
        }
        self.holder = Some(Holder {
            connection,
            floor_percent: floor_percent.clamp(LAST_RESORT_FLOOR, 100),
        });
        self.apply(readings)
    }

    /// `release` from `connection`.
    pub fn release(&mut self, connection: u64) -> Reply {
        if self.drop_holder(connection) {
            Reply::Released
        } else {
            Reply::Error
        }
    }

    /// `remove`: the app is being uninstalled. Lets go whoever holds, and only with the flag off
    /// deletes the folders: the marker must outlive a flag that could not be cleared.
    pub fn remove(&mut self) -> Reply {
        if self.stopped {
            return Reply::Error;
        }
        self.holder = None;
        if !self.clear() {
            return Reply::Error;
        }
        log::event("powerd.removing", &[]);
        self.removed = true;
        match self.folders.remove() {
            Ok(()) => Reply::Removed,
            Err(error) => {
                log::failure("powerd.remove_failed", &error);
                Reply::Error
            }
        }
    }

    /// Whether a `remove` was the last word, so that the socket's folder goes too.
    pub fn removed(&self) -> bool {
        self.removed
    }

    /// The connection ended, however it did.
    pub fn disconnect(&mut self, connection: u64) {
        self.drop_holder(connection);
    }

    /// The periodic look at the machine: lets go when a reason to has come, and holds again when
    /// it has gone, for as long as a connection holds. With none, a flag that could not be turned
    /// off when the last one left is tried again.
    pub fn tick(&mut self, readings: Readings) {
        if self.holder.is_some() {
            self.apply(readings);
        } else {
            self.clear();
        }
    }

    /// The helper ends.
    pub fn shutdown(&mut self) {
        self.stopped = true;
        self.holder = None;
        self.clear();
    }

    fn drop_holder(&mut self, connection: u64) -> bool {
        if self
            .holder
            .as_ref()
            .is_none_or(|holder| holder.connection != connection)
        {
            return false;
        }
        self.holder = None;
        self.clear()
    }

    fn apply(&mut self, readings: Readings) -> Reply {
        let Some(holder) = &self.holder else {
            return Reply::Error;
        };
        if let Some(reason) = lift_reason(holder.floor_percent, readings) {
            return if self.clear() {
                Reply::Lifted(reason)
            } else {
                Reply::Error
            };
        }
        match self.engage() {
            Ok(()) => Reply::Held,
            Err(kind) => {
                log::event("powerd.engage_failed", &[("kind", kind)]);
                Reply::Error
            }
        }
    }

    /// Makes the flag on, writing the marker first when the helper is the one turning it on.
    fn engage(&mut self) -> Result<(), &'static str> {
        let on = self.flag.is_on().map_err(|_| "read_flag")?;
        if on {
            // Ours (the marker says so) or the person's: either way there is nothing to set.
            return Ok(());
        }
        let written = !self.marker.exists();
        if written {
            self.marker.write().map_err(|_| "write_marker")?;
        }
        if self.flag.set(true).is_err() {
            if written && self.marker.remove().is_err() {
                // The marker stays, though the flag was never set: the next start finds the flag
                // off and clears nothing, so it is a leftover and not a flag left on.
                log::event("powerd.clear_failed", &[("kind", "remove_marker")]);
            }
            return Err("set_flag");
        }
        Ok(())
    }

    /// Turns the flag off when the helper set it, and only then. The marker is the only record
    /// that the flag is the helper's: it stays until the flag reads off, so a failure is tried
    /// again at the next start. `false` when the flag it set is not known to be off.
    fn clear(&mut self) -> bool {
        if !self.marker.exists() {
            return true;
        }
        if self.flag.set(false).is_err() {
            log::event("powerd.clear_failed", &[("kind", "set_flag")]);
            return false;
        }
        if !matches!(self.flag.is_on(), Ok(false)) {
            log::event("powerd.clear_failed", &[("kind", "read_flag")]);
            return false;
        }
        if self.marker.remove().is_err() {
            log::event("powerd.clear_failed", &[("kind", "remove_marker")]);
        }
        true
    }
}

/// Why a holder at `floor_percent` should not have the flag on now.
fn lift_reason(floor_percent: u8, readings: Readings) -> Option<Lifted> {
    if readings.thermal_serious {
        return Some(Lifted::Thermal);
    }
    let source = readings.source;
    // A battery that does not say its charge cannot be held to a floor, as the engine's rule has it.
    let low = source
        .percent
        .is_some_and(|percent| percent <= floor_percent);
    // A floor of 100 is "never on battery": any use of the battery lets go.
    (source.on_battery && (low || floor_percent >= 100)).then_some(Lifted::Battery)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakes::{FakeFlag, FakeFolders, FakeMarker, World};
    use std::sync::{Arc, Mutex};

    fn controller(world: &Arc<Mutex<World>>) -> Controller {
        Controller::new(
            Box::new(FakeFlag(Arc::clone(world))),
            Box::new(FakeMarker(Arc::clone(world))),
            Box::new(FakeFolders(Arc::clone(world))),
        )
    }

    fn mains() -> Readings {
        Readings {
            source: Source::MAINS,
            thermal_serious: false,
        }
    }

    fn battery(percent: u8) -> Readings {
        Readings {
            source: Source {
                on_battery: true,
                percent: Some(percent),
            },
            thermal_serious: false,
        }
    }

    fn state(world: &Arc<Mutex<World>>) -> (bool, bool) {
        let world = world.lock().unwrap();
        (world.flag, world.marker)
    }

    #[test]
    fn a_hold_sets_the_flag_after_the_marker_and_a_release_clears_both() {
        let world = Arc::default();
        let mut controller = controller(&world);
        assert_eq!(controller.hold(1, 20, mains()), Reply::Held);
        assert_eq!(state(&world), (true, true));
        assert_eq!(controller.release(1), Reply::Released);
        assert_eq!(state(&world), (false, false));
    }

    #[test]
    fn a_flag_that_was_already_on_is_never_cleared() {
        let world = Arc::new(Mutex::new(World {
            flag: true,
            ..World::default()
        }));
        let mut controller = controller(&world);
        assert_eq!(controller.hold(1, 20, mains()), Reply::Held);
        assert_eq!(state(&world), (true, false), "no marker: it is not ours");
        assert_eq!(
            controller.hold(1, 20, battery(3)),
            Reply::Lifted(Lifted::Battery)
        );
        controller.disconnect(1);
        controller.tick(mains());
        controller.shutdown();
        assert_eq!(state(&world), (true, false));
        assert!(
            world.lock().unwrap().sets.is_empty(),
            "the helper never touched it"
        );
    }

    #[test]
    fn a_closed_connection_clears_the_flag() {
        let world = Arc::default();
        let mut controller = controller(&world);
        controller.hold(1, 20, mains());
        controller.disconnect(1);
        assert_eq!(state(&world), (false, false));
    }

    #[test]
    fn a_second_connection_is_busy_and_cannot_release_the_first() {
        let world = Arc::default();
        let mut controller = controller(&world);
        controller.hold(1, 20, mains());
        assert_eq!(controller.hold(2, 20, mains()), Reply::Busy);
        assert_eq!(controller.release(2), Reply::Error);
        controller.disconnect(2);
        assert_eq!(state(&world), (true, true));
        controller.disconnect(1);
        assert_eq!(controller.hold(2, 20, mains()), Reply::Held);
    }

    #[test]
    fn the_battery_at_the_floor_lifts_the_flag_and_holds_again_above_it() {
        let world = Arc::default();
        let mut controller = controller(&world);
        assert_eq!(controller.hold(1, 30, battery(31)), Reply::Held);
        assert_eq!(
            controller.hold(1, 30, battery(30)),
            Reply::Lifted(Lifted::Battery)
        );
        assert_eq!(state(&world), (false, false));
        controller.tick(mains());
        assert_eq!(state(&world), (true, true), "mains power holds again");
    }

    #[test]
    fn the_tick_lets_go_without_a_message_from_the_engine() {
        let world = Arc::default();
        let mut controller = controller(&world);
        controller.hold(1, 20, battery(80));
        controller.tick(battery(19));
        assert_eq!(state(&world), (false, false));
    }

    #[test]
    fn the_helper_has_a_floor_of_its_own() {
        let world = Arc::default();
        let mut controller = controller(&world);
        assert_eq!(controller.hold(1, 0, battery(6)), Reply::Held);
        assert_eq!(
            controller.hold(1, 0, battery(LAST_RESORT_FLOOR)),
            Reply::Lifted(Lifted::Battery)
        );
    }

    #[test]
    fn never_on_battery_lifts_at_once_and_mains_power_holds() {
        let world = Arc::default();
        let mut controller = controller(&world);
        assert_eq!(
            controller.hold(1, 100, battery(100)),
            Reply::Lifted(Lifted::Battery)
        );
        let unknown = Readings {
            source: Source {
                on_battery: true,
                percent: None,
            },
            thermal_serious: false,
        };
        assert_eq!(
            controller.hold(1, 100, unknown),
            Reply::Lifted(Lifted::Battery)
        );
        assert_eq!(controller.hold(1, 100, mains()), Reply::Held);
    }

    #[test]
    fn a_battery_that_does_not_say_its_charge_keeps_the_hold_under_a_floor() {
        let world = Arc::default();
        let mut controller = controller(&world);
        let unknown = Readings {
            source: Source {
                on_battery: true,
                percent: None,
            },
            thermal_serious: false,
        };
        assert_eq!(controller.hold(1, 20, unknown), Reply::Held);
    }

    #[test]
    fn serious_heat_lifts_the_flag_on_mains_power_too() {
        let world = Arc::default();
        let mut controller = controller(&world);
        let hot = Readings {
            thermal_serious: true,
            ..mains()
        };
        assert_eq!(controller.hold(1, 20, hot), Reply::Lifted(Lifted::Thermal));
        assert_eq!(state(&world), (false, false));
        assert_eq!(controller.hold(1, 20, mains()), Reply::Held);
    }

    #[test]
    fn a_run_that_crashed_while_holding_is_cleaned_up_at_the_next_start() {
        let world = Arc::new(Mutex::new(World {
            flag: true,
            marker: true,
            ..World::default()
        }));
        controller(&world).recover();
        assert_eq!(state(&world), (false, false));
    }

    #[test]
    fn a_start_with_no_marker_leaves_the_flag_alone() {
        let world = Arc::new(Mutex::new(World {
            flag: true,
            ..World::default()
        }));
        controller(&world).recover();
        assert_eq!(state(&world), (true, false));
    }

    #[test]
    fn shutdown_clears_what_the_helper_set_and_a_late_hold_cannot_set_it_again() {
        let world = Arc::default();
        let mut controller = controller(&world);
        controller.hold(1, 20, mains());
        controller.shutdown();
        assert_eq!(state(&world), (false, false));
        assert_eq!(controller.hold(1, 20, mains()), Reply::Error);
        assert_eq!(controller.hold(2, 20, mains()), Reply::Error);
        controller.tick(mains());
        assert_eq!(state(&world), (false, false));
    }

    #[test]
    fn a_flag_that_cannot_be_cleared_keeps_its_marker_for_the_next_start() {
        let world = Arc::default();
        let mut controller = controller(&world);
        controller.hold(1, 20, mains());
        world.lock().unwrap().fail_set = true;
        assert_eq!(controller.release(1), Reply::Error);
        assert_eq!(state(&world), (true, true));
        world.lock().unwrap().fail_set = false;
        controller.recover();
        assert_eq!(state(&world), (false, false));
    }

    #[test]
    fn release_and_lift_answer_error_when_clearing_the_flag_fails() {
        for (fail_set, stuck) in [(true, false), (false, true)] {
            let world = Arc::default();
            let mut controller = controller(&world);
            controller.hold(1, 20, mains());
            {
                let mut world = world.lock().unwrap();
                world.fail_set = fail_set;
                world.stuck = stuck;
            }
            assert_eq!(controller.hold(1, 20, battery(10)), Reply::Error);
            let hot = Readings {
                thermal_serious: true,
                ..mains()
            };
            assert_eq!(controller.hold(1, 20, hot), Reply::Error);
            assert_eq!(controller.release(1), Reply::Error);
            controller.tick(mains());
            assert_eq!(state(&world), (true, true));
            {
                let mut world = world.lock().unwrap();
                (world.fail_set, world.stuck) = (false, false);
            }
            controller.tick(mains());
            assert_eq!(state(&world), (false, false));
        }
    }

    #[test]
    fn a_flag_that_cannot_be_set_answers_an_error_and_leaves_no_marker() {
        let world = Arc::<Mutex<World>>::default();
        world.lock().unwrap().fail_set = true;
        let mut controller = controller(&world);
        assert_eq!(controller.hold(1, 20, mains()), Reply::Error);
        assert_eq!(
            state(&world),
            (false, false),
            "no marker for a flag that was never set"
        );
    }

    #[test]
    fn a_remove_lets_go_whoever_holds_deletes_the_folders_and_a_later_hold_works_again() {
        let world = Arc::default();
        let mut controller = controller(&world);
        controller.hold(1, 20, mains());
        assert_eq!(controller.remove(), Reply::Removed);
        assert_eq!(state(&world), (false, false));
        assert!(controller.removed());
        assert_eq!(world.lock().unwrap().folders, ["removed"]);
        assert_eq!(controller.hold(2, 20, mains()), Reply::Held);
        assert!(!controller.removed(), "the socket's folder stays");
        assert_eq!(world.lock().unwrap().folders, ["removed", "restored"]);
    }

    #[test]
    fn a_remove_with_a_flag_that_cannot_be_cleared_deletes_nothing() {
        // A flag of the helper's that the system will not clear: it refuses, or it says it did
        // and the flag still reads on.
        for (fail_set, stuck) in [(true, false), (false, true)] {
            let world = Arc::new(Mutex::new(World {
                flag: true,
                marker: true,
                fail_set,
                stuck,
                ..World::default()
            }));
            let mut controller = controller(&world);
            assert_eq!(controller.remove(), Reply::Error);
            assert_eq!(
                state(&world),
                (true, true),
                "the marker stays with the flag"
            );
            assert!(!controller.removed() && world.lock().unwrap().folders.is_empty());
        }
    }

    #[test]
    fn a_remove_leaves_a_flag_of_the_persons_and_says_when_a_folder_stays() {
        let world = Arc::<Mutex<World>>::default();
        world.lock().unwrap().flag = true;
        world.lock().unwrap().fail_remove = true;
        let mut controller = controller(&world);
        assert_eq!(controller.remove(), Reply::Error);
        assert!(world.lock().unwrap().flag && world.lock().unwrap().sets.is_empty());
        controller.shutdown();
        world.lock().unwrap().fail_remove = false;
        assert_eq!(controller.remove(), Reply::Error, "the helper is ending");
    }

    #[test]
    fn the_marker_is_written_before_the_flag_is_set() {
        // The fake's `set` sees the marker already there, which a crash between the two would too.
        struct Ordered(Arc<Mutex<World>>);
        impl Flag for Ordered {
            fn is_on(&mut self) -> io::Result<bool> {
                Ok(false)
            }
            fn set(&mut self, on: bool) -> io::Result<()> {
                assert!(!on || self.0.lock().unwrap().marker, "marker first");
                Ok(())
            }
        }
        let world = Arc::default();
        let mut controller = Controller::new(
            Box::new(Ordered(Arc::clone(&world))),
            Box::new(FakeMarker(Arc::clone(&world))),
            Box::new(FakeFolders(Arc::clone(&world))),
        );
        assert_eq!(controller.hold(1, 20, mains()), Reply::Held);
    }
}
