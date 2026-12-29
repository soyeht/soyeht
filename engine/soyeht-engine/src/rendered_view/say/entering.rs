//! The second half of typing a message into a terminal pane: after the paste went in whole, look
//! at the screen again, confirm the harness drew it, and write or withhold the Enter.

use super::{
    Looked, Target, busy,
    inbox::{self, by_hand},
    no_prompt, set_left,
    target::SeenMark,
    unread,
};
use crate::{
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
    input::Pasted,
    offload::Offload,
    rendered_view::look::{self, At},
    screen::GaveUp,
    terminal_status,
    tick_due::within_ms,
};
use std::time::Duration;

/// The waits before each further look for the pasted message, the time the harness takes to draw
/// it.
const ENTER_PAUSES_MS: [u64; 5] = [50, 100, 200, 400, 800];
/// The longest the looks for it hold the pane's input back, the Enter withheld after.
const ENTER_WITHIN_MS: i64 = 3_000;

fn not_drawn() -> errors::Error {
    errors::terminal_only("The pane's screen does not show the message in the input line")
}

/// The screen as it was when the message was pasted into it: what shows that the harness drew the
/// paste since.
pub(super) struct Before {
    pub(super) at: At,
    pub(super) input: Vec<String>,
}

/// A message pasted, whose Enter is still to be written or withheld.
pub(super) struct Entering {
    pub(super) target: Target,
    pub(super) message: String,
    /// What was told and typed, this message's own input included.
    pub(super) seen: SeenMark,
    pub(super) before: Before,
    pub(super) pasted: Pasted,
    pub(super) looks: usize,
    pub(super) since_ms: i64,
}

impl Entering {
    /// The second check, before the Enter: what the engine was told, and the screen again.
    /// For a hand-started harness, also reads the foreground anew off the lock (contract 29, H3).
    pub(super) fn look(self, core: &mut Core) -> Result<Outcome> {
        if let Err(error) = self.target.undisturbed(core, self.seen) {
            return self.pasted.withhold(core, &error);
        }
        let Some((at, sight)) = self.target.sight(core) else {
            return self.pasted.withhold(core, &no_prompt());
        };
        let scan = if self.target.is_by_hand() {
            let Some(scan) = by_hand::scan(core, self.target.pane_id()) else {
                return self.pasted.withhold(core, &busy());
            };
            Some((scan.supervisor(), scan))
        } else {
            None
        };
        let now = core.now_ms();
        let left_ms = if within_ms(now, self.since_ms, ENTER_WITHIN_MS) {
            let until = self.since_ms.saturating_add(ENTER_WITHIN_MS);
            u64::try_from(until.saturating_sub(now)).unwrap_or(0)
        } else {
            0
        };
        let message = self.message.clone();
        let pane_id = self.target.pane_id().to_owned();
        let (used, scan) = scan.unzip();
        Ok(Outcome::Offload(Offload::new(
            super::SCREEN_TIMEOUT,
            look::ANSWER_DEADLINE.min(Duration::from_millis(left_ms)),
            move || {
                let scanned = scan.map(|scan| scan.run());
                Ok((scanned, sight.prompted(&message)))
            },
            move |core, done| {
                let (scanned, looked) = match done {
                    Ok((scanned, looked)) => (scanned, looked),
                    // ignored: the only failure of a background look is its deadline.
                    Err(_) => (None, Looked::GaveUp(GaveUp::TooSlow)),
                };
                if let (Some(used), Some(scanned)) = (used.as_ref(), scanned)
                    && let Err(error) = core.finish_foreground(used, scanned, &[pane_id])
                {
                    return self.pasted.withhold(core, &error);
                }
                self.judge(core, at, looked)
            },
        )))
    }

    /// Writes the Enter when nothing was told or typed, the screen looked at is still the one the
    /// pane has and it shows the message the harness drew into its input line. From this hold of
    /// the lock to the write, nothing is looked at again.
    fn judge(self, core: &mut Core, at: At, looked: Looked) -> Result<Outcome> {
        // What was told says more than what was not seen on the screen.
        if let Err(error) = self.target.undisturbed(core, self.seen) {
            return self.pasted.withhold(core, &error);
        }
        if look::now_at(core, self.target.pane_id()) != Some(at) {
            return self.again(core, unread);
        }
        let prompt = match looked {
            Looked::Prompt(prompt) => prompt,
            // The harness draws the paste as it is looked at: what shows no prompt is looked at
            // again.
            Looked::NoPrompt => return self.again(core, no_prompt),
            Looked::GaveUp(GaveUp::TooSlow) => return self.again(core, unread),
            Looked::GaveUp(GaveUp::TooLarge) => return self.pasted.withhold(core, &no_prompt()),
        };
        if self.target.is_by_hand() && prompt.working {
            return self.again(core, no_prompt);
        }
        // The pane wrote since the paste, and its input line is another than the one before.
        let drawn = at.wrote_since(self.before.at) && prompt.input != self.before.input;
        if !drawn {
            return self.again(core, not_drawn);
        }
        if !prompt.holds {
            return self.again(core, no_prompt);
        }
        let pane_id = self.target.pane_id().to_owned();
        let stored_id = self.target.stored_id().map(str::to_owned);
        let reports = terminal_status::current_count(core);
        Ok(self.pasted.submit(move |core| {
            set_left(core, &pane_id, false);
            if let Some(id) = stored_id {
                inbox::mark_typed(core, &pane_id, &id, reports);
            }
        }))
    }

    /// Looks again after a wait, or gives the Enter up saying `why`.
    fn again(mut self, core: &mut Core, why: fn() -> errors::Error) -> Result<Outcome> {
        let pause = ENTER_PAUSES_MS.get(self.looks).copied();
        let Some(pause) =
            pause.filter(|_| within_ms(core.now_ms(), self.since_ms, ENTER_WITHIN_MS))
        else {
            return self.pasted.withhold(core, &why());
        };
        self.looks += 1;
        let pause = Duration::from_millis(pause);
        Ok(Outcome::Offload(Offload::new(
            super::SCREEN_TIMEOUT,
            look::ANSWER_DEADLINE,
            move || {
                std::thread::sleep(pause);
                Ok(())
            },
            // A wait that was not taken in time is a wait over: the look checks the time itself.
            move |core, _| self.look(core),
        )))
    }
}
