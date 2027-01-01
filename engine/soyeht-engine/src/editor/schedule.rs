//! When the editor's background effects (autosave, disk watch) are due, and the
//! retry backoff for the ones that fail.
//!
//! An effect that keeps failing, for example because the file or its workspace
//! folder is gone, must not run and log on every tick. Each effect of each
//! open file owns a [`Streak`]: every consecutive failure doubles the wait up
//! to `MAX_RETRY_MS` and only some failures are reported (see `crate::streak`).

use super::service::{Service, autosave_ms};
use crate::{streak::Streak, tick_due::Pause};
use soyeht_protocol::EditorSaveFailure;

/// Interval between two disk checks of a watched file.
pub(super) const WATCH_INTERVAL_MS: i64 = 250;

/// Longest wait between two attempts of a failing effect.
const MAX_RETRY_MS: i64 = 60_000;

/// The failure streak of a file's autosave: its normal interval is the autosave delay.
pub(super) fn save_backoff() -> Streak {
    Streak::retrying(autosave_ms(), MAX_RETRY_MS)
}

/// The failure streak of a file's disk watch.
pub(super) const fn watch_backoff() -> Streak {
    Streak::retrying(WATCH_INTERVAL_MS, MAX_RETRY_MS)
}

/// What a person has to know about the autosave of an open file, besides when it is due.
#[derive(Debug, Default)]
pub(super) struct SaveState {
    /// Why the last attempt failed, until an attempt succeeds or the person asks to save again.
    pub failure: Option<EditorSaveFailure>,
    /// The person asked to save: a file that is gone from the disk is created again by the
    /// next attempt. An autosave never does, so a file deleted on purpose is not brought back
    /// by the draft left in its tab.
    pub recreate: bool,
    /// When the person last asked for a save: a failure of an attempt made before it says nothing
    /// of it. It grows with each request, and past those of the same file opened before.
    pub generation: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Effect {
    Save,
    Watch,
}

impl Effect {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Save => "save",
            Self::Watch => "watch",
        }
    }
}

/// What the caller must log for one failed attempt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Failure {
    pub attempts: u32,
    pub retry_in_ms: i64,
    pub report: bool,
}

impl Service {
    pub fn due_saves(&self, now_ms: i64) -> Vec<String> {
        self.open
            .iter()
            .filter(|(_, item)| item.save_due.is_some_and(|due| due.is_over(now_ms)))
            .map(|(file_id, _)| file_id.clone())
            .collect()
    }

    /// When each open file next needs the tick: its autosave (unless `saves` is off) and, while it
    /// is watched, its disk check.
    pub(super) fn waits(&self, saves: bool) -> impl Iterator<Item = (&str, Pause)> {
        self.open.iter().flat_map(move |(file_id, item)| {
            let save = item.save_due.filter(|_| saves);
            let watch = item.file.watching.then_some(item.watch_due);
            let waits = [save, watch].into_iter().flatten();
            waits.map(move |wait| (file_id.as_str(), wait))
        })
    }

    pub fn due_watches(&self, now_ms: i64) -> Vec<String> {
        self.open
            .iter()
            .filter(|(_, item)| item.file.watching && item.watch_due.is_over(now_ms))
            .map(|(file_id, _)| file_id.clone())
            .collect()
    }

    pub fn checked_watch(&mut self, file_id: &str, now_ms: i64) {
        if let Some(item) = self.open.get_mut(file_id) {
            item.watch_due = Pause::new(now_ms, WATCH_INTERVAL_MS);
        }
    }

    /// Why the file's last save failed, for the clients to show.
    pub(crate) fn save_failure(&self, file_id: &str) -> Option<EditorSaveFailure> {
        self.open.get(file_id)?.save_state.failure.clone()
    }

    /// The person asked to save now: the failure shown is forgotten, the backoff starts over,
    /// the next tick saves and a file gone from the disk is created again. Nothing happens
    /// for a file with no draft.
    pub(super) fn save_requested(&mut self, file_id: &str, now_ms: i64) {
        let Some(item) = self.open.get_mut(file_id) else {
            return;
        };
        if item.file.draft_text.is_none() || item.file.conflict_text.is_some() {
            return;
        }
        item.save_state.failure = None;
        item.save_state.recreate = true;
        item.save_state.generation = now_ms.max(item.save_state.generation.saturating_add(1));
        item.save_backoff.succeed();
        item.save_due = Some(Pause::new(now_ms, 0));
    }

    pub(super) fn save_generation(&self, file_id: &str) -> i64 {
        self.open
            .get(file_id)
            .map_or(0, |item| item.save_state.generation)
    }

    /// Whether the next attempt may create the file again; the answer is used up by it.
    pub(super) fn take_recreate(&mut self, file_id: &str) -> bool {
        self.open
            .get_mut(file_id)
            .is_some_and(|item| std::mem::take(&mut item.save_state.recreate))
    }

    pub fn defer_save(&mut self, file_id: &str, now_ms: i64) {
        if let Some(item) = self.open.get_mut(file_id) {
            item.save_due = Some(Pause::new(now_ms, autosave_ms()));
        }
    }

    /// Records a failed attempt of `kind` and moves the next attempt out by the backoff.
    /// `None` when the file is no longer open.
    pub(crate) fn effect_failed(
        &mut self,
        file_id: &str,
        effect: Effect,
        kind: &str,
        reason: EditorSaveFailure,
        now_ms: i64,
    ) -> Option<Failure> {
        let item = self.open.get_mut(file_id)?;
        if effect == Effect::Save {
            item.save_state.failure = Some(reason);
        }
        let backoff = match effect {
            Effect::Save => &mut item.save_backoff,
            Effect::Watch => &mut item.watch_backoff,
        };
        let report = backoff.fail(kind);
        let failure = Failure {
            attempts: backoff.attempts(),
            retry_in_ms: backoff.next_delay_ms(),
            report,
        };
        let due = Pause::new(now_ms, failure.retry_in_ms);
        match effect {
            Effect::Save => item.save_due = Some(due),
            Effect::Watch => item.watch_due = due,
        }
        Some(failure)
    }

    /// Ends the failure streak of `effect`; returns the attempts it took.
    pub(crate) fn effect_succeeded(&mut self, file_id: &str, effect: Effect) -> Option<u32> {
        let item = self.open.get_mut(file_id)?;
        match effect {
            Effect::Save => {
                item.save_state.failure = None;
                item.save_backoff.succeed()
            }
            Effect::Watch => item.watch_backoff.succeed(),
        }
    }

    #[cfg(test)]
    pub(crate) fn effect_attempts(&self, file_id: &str, effect: Effect) -> u32 {
        self.open.get(file_id).map_or(0, |item| match effect {
            Effect::Save => item.save_backoff.attempts(),
            Effect::Watch => item.watch_backoff.attempts(),
        })
    }
}
