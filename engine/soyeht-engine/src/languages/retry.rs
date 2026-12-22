//! A language server that fails again and again is started again with a backoff, not as fast as
//! its failures come back: one whose program is missing or exits at once would otherwise be
//! started by every tick and every request. The first failure is retried at once, so a single
//! crash costs nothing. The wait ends by the tick, and a decision of the person (the folder's
//! trust) or a park of the server forgets the failures.
//!
//! A missing link to the supervisor is not a failure of any server: nothing is started without
//! one, and the reconciliation of the next link starts what was never started.

use super::{
    parking,
    runtime::{language, language_mut},
};
use crate::{
    core::Core,
    errors::{self, Result},
    streak::Streak,
    tick_due::Next,
};
use soyeht_platform::log::{self, Failure as _};
use std::collections::BTreeMap;

/// The wait after the second failure in a row is four times this; it doubles up to the cap.
const RETRY_BASE_MS: i64 = 250;
const RETRY_CAP_MS: i64 = 30_000;
/// A server that ran this long after it was ready has recovered: its next failure is a first one.
const STABLE_MS: i64 = RETRY_CAP_MS;

struct Retry {
    streak: Streak,
    due_ms: Option<i64>,
    ready_since_ms: Option<i64>,
}

impl Default for Retry {
    fn default() -> Self {
        Self {
            streak: Streak::retrying(RETRY_BASE_MS, RETRY_CAP_MS),
            due_ms: None,
            ready_since_ms: None,
        }
    }
}

/// The failures in a row of each server. Not stored: a restart of the engine starts over.
#[derive(Default)]
pub(super) struct Retries(BTreeMap<String, Retry>);

impl Retries {
    /// Counts one more failure of the server `key`. True when it is to be logged.
    fn fail(&mut self, key: &str, kind: &str, now: i64) -> bool {
        let retry = self.0.entry(key.to_owned()).or_default();
        if retry
            .ready_since_ms
            .take()
            .is_some_and(|since| now.saturating_sub(since) >= STABLE_MS)
        {
            retry.streak.succeed();
        }
        let log = retry.streak.fail(kind);
        retry.due_ms =
            (retry.streak.attempts() > 1).then(|| now.saturating_add(retry.streak.next_delay_ms()));
        log
    }

    /// Notes that the server answered its `initialize`.
    pub(super) fn ready(&mut self, key: &str, now: i64) {
        if let Some(retry) = self.0.get_mut(key) {
            retry.ready_since_ms = Some(now);
        }
    }

    pub(super) fn forget(&mut self, key: &str) {
        self.0.remove(key);
    }

    /// Whether the server `key` must not be started yet.
    pub(super) fn waiting(&self, key: &str, now: i64) -> bool {
        self.due_ms(key).is_some_and(|due| now < due)
    }

    fn due_ms(&self, key: &str) -> Option<i64> {
        self.0.get(key).and_then(|retry| retry.due_ms)
    }

    /// Ends a wait that is over; true once for each.
    fn take_due(&mut self, key: &str, now: i64) -> bool {
        let Some(retry) = self.0.get_mut(key) else {
            return false;
        };
        let over = retry.due_ms.is_some_and(|due| now >= due);
        if over {
            retry.due_ms = None;
        }
        over
    }
}

/// When the tick must start a server again.
pub(super) fn due(core: &Core, next: &mut Next) {
    for key in core.languages.keys() {
        if let Some(due) = core.languages.retries.due_ms(&key) {
            next.at_ms(core.now_ms(), due);
        }
    }
}

impl Core {
    /// Leaves the server unavailable and fails the editor requests waiting for it, after a failure
    /// that stops it.
    pub(super) fn language_failed(&mut self, key: &str, error: &errors::Error) {
        let now = self.now_ms();
        let logged = self.languages.retries.fail(key, &error.failure_kind(), now);
        let marked = self.mark_language_unavailable(key, &error.to_string());
        errors::log_if_failed("engine.lsp_mark_unavailable_failed", marked);
        if logged {
            log::failure("engine.lsp_failed", error);
        }
    }

    /// The server's process ended, or its output was lost. It starts again at once the first
    /// time; after that it is unavailable until its wait ends.
    pub(super) fn language_ended(&mut self, key: &str, kind: &str, detail: &str) -> Result<()> {
        let now = self.now_ms();
        if self.languages.retries.fail(key, kind, now) {
            log::event("engine.lsp_ended", &[("kind", kind)]);
        }
        if self.languages.retries.waiting(key, now) {
            self.mark_language_unavailable(key, detail)
        } else {
            self.restart_language_server(key, detail)
        }
    }

    /// Starts the server `key` again when its wait is over and something still needs it.
    pub(super) fn retry_language_server(&mut self, key: &str) {
        let now = self.now_ms();
        if !self.languages.retries.take_due(key, now) {
            return;
        }
        if let Err(error) = self.start_after_wait(key) {
            self.language_failed(key, &error);
        }
    }

    fn start_after_wait(&mut self, key: &str) -> Result<()> {
        let server = language(&self.languages, key)?;
        if server.instance_id.is_some()
            || server.refusal().is_some()
            || !parking::requires_process(self, key)?
        {
            return Ok(());
        }
        language_mut(&mut self.languages, key)?.state = soyeht_protocol::LspState::Restarting;
        self.spawn_language_server(key)
    }

    /// Answers at once a request that no process can take now: there is no supervisor, or the
    /// server is waiting to be started again.
    pub(super) fn require_language_process(&self, key: &str) -> Result<()> {
        self.supervisor()?;
        if language(&self.languages, key)?.instance_id.is_none()
            && self.languages.retries.waiting(key, self.now_ms())
        {
            return Err(errors::harness_unavailable(
                "The language server keeps failing and will be started again shortly",
            ));
        }
        Ok(())
    }
}
