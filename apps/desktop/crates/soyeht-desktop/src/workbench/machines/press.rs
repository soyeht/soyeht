//! How long a press of "Try again" on a machine shows (contract 22, section 4): the rule is
//! `Presence`'s, and the time passes here.

use super::Workbench;
use gpui::Context;
use soyeht_client::machines::{MachineId, PRESS_SHOWN};
use std::time::Duration;

/// The person had the machine dialled: that shows for at least `copiedFeedbackMs`, however soon
/// the machine refuses.
pub(super) fn show_dialling(window: &mut Workbench, id: &MachineId, cx: &mut Context<Workbench>) {
    let Some(presence) = window.machines.presences.get_mut(id) else {
        return;
    };
    presence.trying_again(cx.background_executor().now());
    settle_press_in(PRESS_SHOWN, id.clone(), cx);
}

/// Shows what became of the dial of `id` once its press has shown long enough. The time is
/// measured on waking: a timer that wakes early (the system's own may, on Windows) waits again.
fn settle_press_in(mut wait: Duration, id: MachineId, cx: &mut Context<Workbench>) {
    cx.spawn(async move |this, cx| {
        loop {
            cx.background_executor().timer(wait).await;
            // Once the machine is gone nobody waits for its state.
            let left = this.update(cx, |this, cx| {
                let presence = this.machines.presences.get_mut(&id)?;
                let left = presence.settle_press(cx.background_executor().now());
                cx.notify();
                left
            });
            match left {
                Ok(Some(left)) => wait = left,
                Ok(None) => return,
                // ignored: the window is gone, and nobody waits for the machine's state
                Err(_) => return,
            }
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workbench::machines::{form, switch, testing, try_again};
    use gpui::{Entity, TestAppContext};
    use soyeht_client::{
        Event,
        machines::{Reason, RouteEnd},
    };

    /// The machine in view of a new window refuses at the moment "Try again" is pressed.
    fn refused_at_once(cx: &mut TestAppContext) -> (Entity<Workbench>, MachineId) {
        let workbench = testing::window(cx, true);
        let machine = workbench.update(cx, |this, cx| {
            let machine = this.machines.in_view().clone();
            try_again(this, &machine, cx);
            let end = RouteEnd {
                reason: Reason::Refused,
                kind: None,
            };
            let refused = Event::Disconnected("refused".into());
            testing::tell(this, vec![Event::RouteEnded(end), refused], cx);
            machine
        });
        (workbench, machine)
    }

    fn pass(cx: &mut TestAppContext, time: Duration) {
        cx.executor().advance_clock(time);
        cx.run_until_parked();
    }

    fn words(
        cx: &mut TestAppContext,
        workbench: &Entity<Workbench>,
        id: &MachineId,
    ) -> Option<&'static str> {
        workbench.read_with(cx, |this, _| this.machines.presences.get(id)?.words())
    }

    #[gpui::test]
    fn a_refusal_shows_once_the_press_has_shown_whichever_machine_is_in_view(
        cx: &mut TestAppContext,
    ) {
        for away in [false, true] {
            let (workbench, machine) = refused_at_once(cx);
            if away {
                workbench.update(cx, |this, cx| switch(this, &MachineId::local(), cx));
            }
            pass(cx, PRESS_SHOWN - Duration::from_millis(1));
            assert_eq!(words(cx, &workbench, &machine), None);
            pass(cx, Duration::from_millis(1));
            let refused = Some(Reason::Refused.text());
            assert_eq!(words(cx, &workbench, &machine), refused, "away: {away}");
        }
    }

    #[gpui::test]
    fn a_timer_that_wakes_early_waits_for_what_is_left(cx: &mut TestAppContext) {
        let workbench = testing::window(cx, true);
        let early = Duration::from_millis(1);
        let machine = workbench.update(cx, |this, cx| {
            let machine = this.machines.in_view().clone();
            let presence = this.machines.presences.get_mut(&machine).unwrap();
            presence.trying_again(cx.background_executor().now());
            settle_press_in(PRESS_SHOWN - early, machine.clone(), cx);
            testing::tell(this, vec![Event::Disconnected("refused".into())], cx);
            machine
        });
        pass(cx, PRESS_SHOWN - early);
        assert_eq!(words(cx, &workbench, &machine), None);
        pass(cx, early);
        assert!(words(cx, &workbench, &machine).is_some());
    }

    #[gpui::test]
    fn a_machine_removed_while_its_press_shows_stays_removed(cx: &mut TestAppContext) {
        let (workbench, machine) = refused_at_once(cx);
        workbench.update(cx, |this, cx| {
            for _ in 0..2 {
                form::remove(this, &machine, 1, cx);
            }
        });
        pass(cx, PRESS_SHOWN);
        workbench.read_with(cx, |this, _| {
            assert!(!this.machines.has_remote() && this.machines.in_view_is_local());
            assert!(!this.machines.presences.contains_key(&machine));
        });
    }
}
