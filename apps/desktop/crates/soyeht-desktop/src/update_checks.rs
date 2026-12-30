//! The update check of the window (ADR 0122): once at start and then each day while it is on,
//! and whenever the person asks. The work is `soyeht_client::update`; this runs it off the
//! window's thread and keeps the person's choice among the device's own.

use crate::workbench::Workbench;
use gpui::{AppContext as _, Context, Task};
use soyeht_client::{
    local_preferences::LocalPreferences,
    update::{self, Updates},
};
use soyeht_protocol::{
    update::Checked,
    update_policy::{CHECK_INTERVAL_SECONDS, CHECK_RETRY_SECONDS, Failure},
};
use std::{sync::Arc, time::Duration};

impl Workbench {
    /// Reads the person's choice and starts the daily check. Called once, when the window opens.
    pub(crate) fn start_update_checks(&mut self, cx: &mut Context<Self>) {
        let (saved, readable) = match self.preferences.as_deref() {
            Some(directory) => LocalPreferences::load_checked(directory),
            None => (LocalPreferences::default(), true),
        };
        // An unreadable preferences file may have had updates turned off: do not check on our own.
        self.updates = Updates::new(readable && saved.checks_for_updates(), saved.update_floor());
        self.spawn_update_loop(cx, update::check);
    }

    fn spawn_update_loop(
        &mut self,
        cx: &mut Context<Self>,
        check: impl Fn(u64) -> Result<Checked, Failure> + Send + Sync + 'static,
    ) {
        let check = Arc::new(check);
        let first = {
            let check = Arc::clone(&check);
            self.start_update_check(cx, move |floor| check(floor))
        };
        let Some(first) = first else {
            return;
        };
        self.update_loop = Some(cx.spawn(async move |this, cx| {
            let mut task = first;
            loop {
                task.await;
                let Ok(Some(seconds)) = this.update(cx, |this, _| {
                    this.updates
                        .enabled()
                        .then_some(if this.updates.last_failed() {
                            CHECK_RETRY_SECONDS
                        } else {
                            CHECK_INTERVAL_SECONDS
                        })
                }) else {
                    break;
                };
                cx.background_executor()
                    .timer(Duration::from_secs(seconds))
                    .await;
                let Ok(Some(next)) = this.update(cx, |this, cx| {
                    let check = Arc::clone(&check);
                    this.start_update_check(cx, move |floor| check(floor))
                }) else {
                    break;
                };
                task = next;
            }
        }));
    }

    /// Asks now, unless the check is off or one is already running.
    pub(crate) fn run_update_check(&mut self, cx: &mut Context<Self>) {
        self.spawn_update_loop(cx, update::check);
    }

    fn start_update_check(
        &mut self,
        cx: &mut Context<Self>,
        check: impl FnOnce(u64) -> Result<Checked, Failure> + Send + 'static,
    ) -> Option<Task<()>> {
        if !self.updates.begin() {
            return None;
        }
        cx.notify();
        let floor = self.updates.floor();
        let work = cx.background_spawn(async move { check(floor) });
        Some(cx.spawn(async move |this, cx| {
            let result = work.await;
            // ignored: once the window is gone the update fails, and nobody waits for the answer.
            let _ = this.update(cx, |this, cx| {
                this.updates.finish(result);
                this.keep_update_floor();
                cx.notify();
            });
        }))
    }

    /// Writes the highest sequence number read to the device's own choices when it rose.
    fn keep_update_floor(&self) {
        let floor = self.updates.floor();
        if let Some(directory) = self.preferences.as_deref()
            && LocalPreferences::load(directory).update_floor() < floor
            && let Err(error) = LocalPreferences::change(directory, |saved| {
                saved.update_sequence = Some(floor);
            })
        {
            soyeht_platform::log::failure("desktop.update_sequence_not_saved", &error);
        }
    }

    /// The switch of Preferences: applies the choice now and keeps it for the next launch.
    pub(crate) fn set_update_checks(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.updates.set_enabled(enabled);
        if let Some(directory) = self.preferences.as_deref()
            && let Err(error) = LocalPreferences::change(directory, |saved| {
                saved.check_for_updates = Some(enabled);
            })
        {
            soyeht_platform::log::failure("desktop.update_choice_not_saved", &error);
        }
        self.run_update_check(cx);
        cx.notify();
    }
}

#[cfg(test)]
mod restore_tests;
