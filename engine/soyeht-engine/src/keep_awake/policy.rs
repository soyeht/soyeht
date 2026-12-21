//! When the computer is kept awake: the one rule, with no system call, so it is tested with
//! made-up readings.

use soyeht_platform::power::Source;
use soyeht_protocol::PowerPauseReason;

/// What the engine does about the computer's wake lock.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Want {
    /// The person did not ask: nothing is held.
    Off,
    /// Hold it.
    Hold,
    /// The person asked, and the battery says let go.
    Pause(PowerPauseReason),
}

/// The floor that means "never on battery": a computer on a battery is always at or under it.
const NEVER_ON_BATTERY: i64 = 100;

/// On mains power, or with no battery, the lock is held without limit. On a battery it is held
/// while the charge is above `floor` percent, and let go at the floor or under it; a floor of
/// 100 lets go at once. A battery that does not say how full it is cannot be held to a floor,
/// and the person's request stands.
pub(crate) fn decide(keep_awake: bool, floor: i64, source: Source) -> Want {
    if !keep_awake {
        return Want::Off;
    }
    if !source.on_battery {
        return Want::Hold;
    }
    if floor >= NEVER_ON_BATTERY {
        return Want::Pause(PowerPauseReason::BatteryOnly);
    }
    match source.percent {
        Some(percent) if i64::from(percent) <= floor => Want::Pause(PowerPauseReason::BatteryFloor),
        _ => Want::Hold,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn battery(percent: Option<u8>) -> Source {
        Source {
            on_battery: true,
            percent,
        }
    }

    #[test]
    fn nothing_is_held_unless_it_was_asked() {
        for source in [Source::MAINS, battery(Some(80))] {
            assert_eq!(decide(false, 20, source), Want::Off);
        }
    }

    #[test]
    fn on_mains_power_it_is_held_whatever_the_floor() {
        for floor in [10, 20, 100] {
            assert_eq!(decide(true, floor, Source::MAINS), Want::Hold);
            // The charge of a battery on the charger is not a reason to let go.
            let charging = Source {
                on_battery: false,
                percent: Some(3),
            };
            assert_eq!(decide(true, floor, charging), Want::Hold);
        }
    }

    #[test]
    fn on_a_battery_it_is_held_above_the_floor_and_let_go_at_it() {
        assert_eq!(decide(true, 20, battery(Some(21))), Want::Hold);
        assert_eq!(
            decide(true, 20, battery(Some(20))),
            Want::Pause(PowerPauseReason::BatteryFloor)
        );
        assert_eq!(
            decide(true, 20, battery(Some(0))),
            Want::Pause(PowerPauseReason::BatteryFloor)
        );
        assert_eq!(decide(true, 50, battery(Some(51))), Want::Hold);
    }

    #[test]
    fn never_on_battery_lets_go_as_soon_as_the_battery_is_in_use() {
        assert_eq!(
            decide(true, 100, battery(Some(100))),
            Want::Pause(PowerPauseReason::BatteryOnly)
        );
        assert_eq!(
            decide(true, 100, battery(None)),
            Want::Pause(PowerPauseReason::BatteryOnly)
        );
    }

    #[test]
    fn a_battery_that_does_not_say_its_charge_keeps_the_hold() {
        assert_eq!(decide(true, 20, battery(None)), Want::Hold);
    }

    #[test]
    fn power_returning_holds_again_and_the_floor_moves_the_line() {
        let low = battery(Some(15));
        assert!(matches!(decide(true, 20, low), Want::Pause(_)));
        assert_eq!(decide(true, 10, low), Want::Hold);
        assert_eq!(decide(true, 20, Source::MAINS), Want::Hold);
    }
}
