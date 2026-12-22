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
    /// The person asked, and the battery, or the lack of an agent at work, says let go.
    Pause(PowerPauseReason),
}

impl Want {
    /// Let go only because no agent is at work.
    pub(crate) fn is_idle(&self) -> bool {
        *self == Self::Pause(PowerPauseReason::NoAgentWorking)
    }
}

/// What the agents are at, for the mode that follows their work (`work`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Agents {
    /// One is at work.
    Working,
    /// None is, and the computer is still kept, until `until_ms` in the engine's clock: the grace
    /// after work, or a pane that waits for the person.
    Lingering { until_ms: i64 },
    /// None is, and nothing keeps the computer for them.
    Idle,
}

/// What is asked of the lock: the two settings, and what the agents are at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Wish {
    /// `power.keepAwake`.
    pub(crate) keep_awake: bool,
    /// `power.keepAwakeOnlyWhileAgentsWork`.
    pub(crate) only_while_working: bool,
    pub(crate) agents: Agents,
}

/// The floor that means "never on battery": a computer on a battery is always at or under it.
const NEVER_ON_BATTERY: i64 = 100;

/// On mains power, or with no battery, the lock is held without limit. On a battery it is held
/// while the charge is above `floor` percent, and let go at the floor or under it; a floor of
/// 100 lets go at once. A battery that does not say how full it is cannot be held to a floor,
/// and the person's request stands. Asked for only while an agent works, it is let go when none
/// does; the battery's reason comes first, since the lock would not be held for work either.
pub(crate) fn decide(wish: Wish, floor: i64, source: Source) -> Want {
    if !wish.keep_awake {
        return Want::Off;
    }
    if source.on_battery {
        if floor >= NEVER_ON_BATTERY {
            return Want::Pause(PowerPauseReason::BatteryOnly);
        }
        if source
            .percent
            .is_some_and(|percent| i64::from(percent) <= floor)
        {
            return Want::Pause(PowerPauseReason::BatteryFloor);
        }
    }
    if wish.only_while_working && wish.agents == Agents::Idle {
        return Want::Pause(PowerPauseReason::NoAgentWorking);
    }
    Want::Hold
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

    /// The person asked for the lock whatever the agents do.
    fn always() -> Wish {
        Wish {
            keep_awake: true,
            only_while_working: false,
            agents: Agents::Idle,
        }
    }

    fn while_working(agents: Agents) -> Wish {
        Wish {
            only_while_working: true,
            agents,
            ..always()
        }
    }

    #[test]
    fn nothing_is_held_unless_it_was_asked() {
        for only_while_working in [false, true] {
            let wish = Wish {
                keep_awake: false,
                only_while_working,
                agents: Agents::Working,
            };
            for source in [Source::MAINS, battery(Some(80))] {
                assert_eq!(decide(wish, 20, source), Want::Off);
            }
        }
    }

    #[test]
    fn on_mains_power_it_is_held_whatever_the_floor() {
        for floor in [10, 20, 100] {
            assert_eq!(decide(always(), floor, Source::MAINS), Want::Hold);
            // The charge of a battery on the charger is not a reason to let go.
            let charging = Source {
                on_battery: false,
                percent: Some(3),
            };
            assert_eq!(decide(always(), floor, charging), Want::Hold);
        }
    }

    #[test]
    fn on_a_battery_it_is_held_above_the_floor_and_let_go_at_it() {
        assert_eq!(decide(always(), 20, battery(Some(21))), Want::Hold);
        assert_eq!(
            decide(always(), 20, battery(Some(20))),
            Want::Pause(PowerPauseReason::BatteryFloor)
        );
        assert_eq!(
            decide(always(), 20, battery(Some(0))),
            Want::Pause(PowerPauseReason::BatteryFloor)
        );
        assert_eq!(decide(always(), 50, battery(Some(51))), Want::Hold);
    }

    #[test]
    fn never_on_battery_lets_go_as_soon_as_the_battery_is_in_use() {
        assert_eq!(
            decide(always(), 100, battery(Some(100))),
            Want::Pause(PowerPauseReason::BatteryOnly)
        );
        assert_eq!(
            decide(always(), 100, battery(None)),
            Want::Pause(PowerPauseReason::BatteryOnly)
        );
    }

    #[test]
    fn a_battery_that_does_not_say_its_charge_keeps_the_hold() {
        assert_eq!(decide(always(), 20, battery(None)), Want::Hold);
    }

    #[test]
    fn power_returning_holds_again_and_the_floor_moves_the_line() {
        let low = battery(Some(15));
        assert!(matches!(decide(always(), 20, low), Want::Pause(_)));
        assert_eq!(decide(always(), 10, low), Want::Hold);
        assert_eq!(decide(always(), 20, Source::MAINS), Want::Hold);
    }

    #[test]
    fn asked_only_while_an_agent_works_it_is_held_for_the_work_alone() {
        for agents in [Agents::Working, Agents::Lingering { until_ms: 1 }] {
            assert_eq!(decide(while_working(agents), 20, Source::MAINS), Want::Hold);
        }
        assert_eq!(
            decide(while_working(Agents::Idle), 20, Source::MAINS),
            Want::Pause(PowerPauseReason::NoAgentWorking)
        );
        assert_eq!(
            decide(while_working(Agents::Working), 20, battery(Some(21))),
            Want::Hold
        );
    }

    #[test]
    fn the_battery_floor_still_applies_to_an_agent_at_work_and_is_the_reason_told() {
        let lingering = Agents::Lingering { until_ms: 1 };
        for agents in [Agents::Working, lingering, Agents::Idle] {
            assert_eq!(
                decide(while_working(agents), 20, battery(Some(20))),
                Want::Pause(PowerPauseReason::BatteryFloor)
            );
            assert_eq!(
                decide(while_working(agents), 100, battery(Some(90))),
                Want::Pause(PowerPauseReason::BatteryOnly)
            );
        }
    }
}
