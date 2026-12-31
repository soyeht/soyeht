//! What each usage ring shows, and which refreshes run next.
//!
//! Reading happens outside the engine lock: [`Service::prepare_manual`] and
//! [`Service::prepare_automatic`] hand out a [`PreparedRefresh`] that walks the source chains on
//! a worker thread, and [`Service::commit`] folds its outcomes back in. A provider is read by at
//! most one refresh at a time.
//!
//! After a failure the last good reading stays, marked last known, with the failure's reason
//! (CodexBar keeps the previous snapshot). The first failure after a current reading is not
//! shown at all, as CodexBar's consecutive-failure gate hides it.

use crate::streak::Streak;
use soyeht_protocol::{
    UsageProvider, UsageSource, UsageState, UsageUnavailableReason,
    limits::{USAGE_AUTO_REFRESH_INTERVAL_SEC, USAGE_MAX_BACKOFF_SEC},
};
use soyeht_usage::{
    ManualRefresh, Planner, ReadHints, Reading, RefreshOutcome, RefreshPolicy, Trigger, host::Host,
};
use std::sync::Arc;
use tokio::sync::Notify;

/// What the rings showed before a refresh, and what the OpenCode meter followed then.
pub struct Before {
    readings: Vec<Reading>,
    opencode_followed: Option<Option<String>>,
}

pub struct Service {
    planner: Arc<Planner>,
    policy: RefreshPolicy,
    readings: Vec<Reading>,
    failure_streaks: Vec<(UsageProvider, u32)>,
    signed_out: Vec<(UsageProvider, Streak)>,
    /// Providers whose reader panicked, until one of their refreshes ends without a panic.
    panicked: Vec<(UsageProvider, Streak)>,
    in_flight: Vec<UsageProvider>,
    schedules: bool,
    /// The provider the last OpenCode read followed (`None` inside: it followed none), once this
    /// run has read it. A pane that moves OpenCode to another provider changes it.
    opencode_followed: Option<Option<String>>,
    /// What the OpenCode read in flight follows. It is recorded when that read commits, and
    /// dropped when it is abandoned or panics, so the next refresh still sees the change.
    opencode_pending: Option<OpencodeFollow>,
    /// Raised when the background schedule should look at what the panes follow now.
    wake: Arc<Notify>,
}

/// What an OpenCode read in flight follows, applied when its outcome commits.
struct OpencodeFollow {
    /// The provider it follows (`None`: none).
    provider: Option<String>,
    /// What it follows changed, so the reading shown, which is another provider's, is not kept
    /// when the new read fails.
    restarted: bool,
}

/// Refreshes chosen under the engine lock, to be read without it.
pub struct PreparedRefresh {
    planner: Arc<Planner>,
    providers: Vec<UsageProvider>,
    trigger: Trigger,
    now_sec: u64,
    fetched_at: String,
    hints: ReadHints,
}

#[derive(Debug)]
pub struct RefreshBatch {
    now_sec: u64,
    /// A click read it: a click is neither counted in the signed-out streak nor held back.
    manual: bool,
    outcomes: Vec<RefreshOutcome>,
    /// Providers whose reader panicked: they have no outcome, and still have to be released.
    panicked: Vec<UsageProvider>,
}

/// One provider after a commit: what the ring shows now, and whether it should be stored.
#[derive(Debug, Clone, PartialEq)]
pub struct Committed {
    pub shown: Reading,
    pub fresh: bool,
    /// Whether `shown` replaces what is stored on disk: a fresh reading, an expired plan, or a
    /// restarted clear.
    pub persist: bool,
    pub changed: bool,
    /// This answer is to be logged as a signed-out provider: the first one of a streak, and
    /// then each time the count of reads reaches a power of two.
    pub log_signed_out: bool,
    /// The provider's reader panicked in this refresh, and this is the first of its streak: it
    /// is to be logged.
    pub log_panicked: bool,
}

pub enum ManualRefusal {
    RateLimited {
        retry_after_sec: u32,
    },
    /// The provider has a mark and no meter (it is not one of `providers()`): nothing reads it.
    NoMeter,
}

/// A manual refresh that meets a background refresh of the same provider waits this long.
const IN_FLIGHT_RETRY_SEC: u32 = 5;

impl PreparedRefresh {
    pub fn providers(&self) -> &[UsageProvider] {
        &self.providers
    }

    /// Reads every provider in parallel; each chain bounds its own waits.
    pub fn read(self) -> RefreshBatch {
        let (outcomes, panicked) = std::thread::scope(|scope| {
            let handles: Vec<_> = self
                .providers
                .iter()
                .map(|provider| {
                    let planner = &self.planner;
                    let fetched_at = &self.fetched_at;
                    let hints = &self.hints;
                    let (trigger, now_sec) = (self.trigger, self.now_sec);
                    let handle = scope.spawn(move || {
                        planner.refresh(provider, trigger, now_sec, fetched_at, hints)
                    });
                    (provider, handle)
                })
                .collect();
            let (mut outcomes, mut panicked) = (Vec::new(), Vec::new());
            for (provider, handle) in handles {
                match handle.join() {
                    Ok(outcome) => outcomes.push(outcome),
                    // The provider is released by the commit, which also logs it.
                    Err(_payload) => panicked.push(provider.clone()),
                }
            }
            (outcomes, panicked)
        });
        RefreshBatch {
            now_sec: self.now_sec,
            manual: self.trigger == Trigger::Manual,
            outcomes,
            panicked,
        }
    }
}

impl Service {
    /// `schedules` is false only for the end-to-end suite, which drives every refresh itself.
    pub fn restore(stored: Vec<Reading>, host: Arc<dyn Host>, schedules: bool) -> Self {
        Self {
            planner: Arc::new(Planner::new(host)),
            policy: RefreshPolicy::default(),
            readings: stored.iter().map(Reading::restored_from_store).collect(),
            failure_streaks: Vec::new(),
            signed_out: Vec::new(),
            panicked: Vec::new(),
            in_flight: Vec::new(),
            schedules,
            opencode_followed: None,
            opencode_pending: None,
            wake: Arc::default(),
        }
    }

    /// The signal the background schedule waits on besides its tick.
    pub fn woken(&self) -> Arc<Notify> {
        Arc::clone(&self.wake)
    }

    /// Asks the background schedule to look now at what the panes follow.
    pub fn wake(&self) {
        self.wake.notify_one();
    }

    pub fn schedules(&self) -> bool {
        self.schedules
    }

    pub fn providers(&self) -> Vec<UsageProvider> {
        self.planner.providers()
    }

    pub fn shown(&self, provider: &UsageProvider, now_sec: u64) -> Reading {
        self.reading(provider)
            .map(|reading| reading.for_display(now_sec))
            .unwrap_or_else(|| self.not_checked(provider, now_sec))
    }

    /// Marks any `ok` reading that has passed the freshness window (or is too far in the future)
    /// as `stale` in place, returning the readings that changed so the engine publishes them once
    /// without reading any provider.
    pub fn expire_stale(&mut self, now_sec: u64) -> Vec<Reading> {
        let mut expired = Vec::new();
        for reading in &mut self.readings {
            let display = reading.for_display(now_sec);
            if display.state != reading.state {
                *reading = display.clone();
                expired.push(display);
            }
        }
        expired
    }

    fn reading(&self, provider: &UsageProvider) -> Option<&Reading> {
        self.readings
            .iter()
            .find(|reading| &reading.provider == provider)
    }

    fn not_checked(&self, provider: &UsageProvider, now_sec: u64) -> Reading {
        Reading {
            provider: provider.clone(),
            state: UsageState::Unavailable,
            unavailable_reason: Some(UsageUnavailableReason::NotChecked),
            primary: None,
            secondary: None,
            activity: None,
            source: self
                .planner
                .sources(provider)
                .into_iter()
                .next()
                .unwrap_or(UsageSource::ClaudeOauthEndpoint),
            fetched_at: String::new(),
            observed_at_sec: now_sec,
        }
    }

    /// A click: every chosen provider, or none when one of them is inside its 30-second limit
    /// or already being read (all or none, ADR 0044).
    pub fn prepare_manual(
        &mut self,
        provider: Option<UsageProvider>,
        now_sec: u64,
        fetched_at: &str,
        hints: ReadHints,
    ) -> Result<PreparedRefresh, ManualRefusal> {
        let metered = self.providers();
        if provider
            .as_ref()
            .is_some_and(|provider| !metered.contains(provider))
        {
            return Err(ManualRefusal::NoMeter);
        }
        let providers = provider.map_or(metered, |provider| vec![provider]);
        let mut wait = providers
            .iter()
            .filter_map(|provider| match self.policy.manual(provider, now_sec) {
                ManualRefresh::Ready => None,
                ManualRefresh::RateLimited { retry_after_sec } => Some(retry_after_sec),
            })
            .max();
        if providers
            .iter()
            .any(|provider| self.in_flight.contains(provider))
        {
            wait = Some(wait.unwrap_or(0).max(IN_FLIGHT_RETRY_SEC));
        }
        if let Some(retry_after_sec) = wait {
            return Err(ManualRefusal::RateLimited { retry_after_sec });
        }
        for provider in &providers {
            self.policy.record_manual(provider, now_sec);
        }
        Ok(self.prepare(providers, Trigger::Manual, now_sec, fetched_at, hints))
    }

    /// The providers the background schedule wants now, if any: those whose interval has run out,
    /// and OpenCode when the pane in use moved it to another provider.
    pub fn prepare_automatic(
        &mut self,
        now_sec: u64,
        fetched_at: &str,
        hints: ReadHints,
    ) -> Option<PreparedRefresh> {
        let due: Vec<UsageProvider> = self
            .providers()
            .into_iter()
            .filter(|provider| !self.in_flight.contains(provider))
            .filter(|provider| {
                self.policy
                    .automatic_due(provider, now_sec, self.reading(provider))
                    || (self.follow_changed(provider, &hints)
                        && self.policy.changed_due(provider, now_sec))
            })
            .collect();
        (!due.is_empty()).then(|| self.prepare(due, Trigger::Automatic, now_sec, fetched_at, hints))
    }

    /// Whether `provider` follows something else than its last read did.
    fn follow_changed(&self, provider: &UsageProvider, hints: &ReadHints) -> bool {
        if *provider != UsageProvider::Opencode {
            return false;
        }
        match self.opencode_followed.as_ref() {
            Some(followed) => followed.as_deref() != hints.opencode_provider(),
            None => self.opencode_source_mismatched(hints),
        }
    }

    /// Whether a restored OpenCode reading came from a source that cannot belong to the active
    /// pane's provider hint.
    fn opencode_source_mismatched(&self, hints: &ReadHints) -> bool {
        let Some(provider) = hints.opencode_provider() else {
            return false;
        };
        let Some(previous) = self.reading(&UsageProvider::Opencode) else {
            return false;
        };
        match previous.source {
            UsageSource::OpencodeGoAllowance => !matches!(provider, "opencode" | "opencode-go"),
            UsageSource::OpencodeZaiPlan => {
                !matches!(provider, "zai-coding-plan" | "zhipuai-coding-plan")
            }
            UsageSource::OpencodeLocalHistory => {
                matches!(provider, "zai-coding-plan" | "zhipuai-coding-plan")
            }
            _ => false,
        }
    }

    fn prepare(
        &mut self,
        providers: Vec<UsageProvider>,
        trigger: Trigger,
        now_sec: u64,
        fetched_at: &str,
        hints: ReadHints,
    ) -> PreparedRefresh {
        self.in_flight.extend(providers.iter().cloned());
        if providers.contains(&UsageProvider::Opencode) {
            self.opencode_pending = Some(OpencodeFollow {
                provider: hints.opencode_provider().map(str::to_owned),
                restarted: self.follow_changed(&UsageProvider::Opencode, &hints),
            });
        }
        PreparedRefresh {
            planner: Arc::clone(&self.planner),
            providers,
            trigger,
            now_sec,
            fetched_at: fetched_at.to_owned(),
            hints,
        }
    }

    /// Releases providers whose refresh never produced a batch.
    pub fn abandon(&mut self, providers: &[UsageProvider]) {
        self.in_flight
            .retain(|provider| !providers.contains(provider));
        if providers.contains(&UsageProvider::Opencode) {
            self.opencode_pending = None;
        }
    }

    /// What the rings show, to put back when the store does not take what a refresh found.
    pub fn before(&self) -> Before {
        Before {
            readings: self.readings.clone(),
            opencode_followed: self.opencode_followed.clone(),
        }
    }

    /// Shows what the rings showed `before`: the store refused the readings that replaced it, and
    /// no client heard of them, so the next refresh that finds the same must still count as a
    /// change, and one that fails must not show the numbers of a provider the pane has left. That
    /// the sources were asked stays: they are not asked again before their time.
    pub fn put_back(&mut self, before: Before) {
        self.readings = before.readings;
        self.opencode_followed = before.opencode_followed;
    }

    pub fn commit(&mut self, batch: RefreshBatch) -> Vec<Committed> {
        let mut committed = Vec::with_capacity(batch.outcomes.len() + batch.panicked.len());
        for provider in &batch.panicked {
            committed.push(self.commit_panicked(provider, batch.now_sec));
        }
        for outcome in batch.outcomes {
            let provider = outcome.reading.provider.clone();
            self.in_flight.retain(|item| item != &provider);
            self.track_panicked(&provider, false);
            self.policy
                .record(&provider, batch.now_sec, outcome.transient.as_ref());
            let log_signed_out = self.track_signed_out(&provider, &outcome.reading, batch.manual);
            let previous = self.reading(&provider).cloned();
            let restarted = self.settle_follow(&provider);
            let fresh = outcome.reading.state == UsageState::Ok;
            let shown = if fresh {
                self.set_streak(&provider, 0);
                outcome.reading
            } else {
                let streak = self.bump_streak(&provider);
                let kept = previous.as_ref().filter(|_| !restarted);
                kept_or_failed(kept, outcome.reading, streak, batch.now_sec)
            };
            let changed = previous.as_ref() != Some(&shown);
            let persist = fresh
                || (changed && (clears_last_reading(&shown) || (restarted && !shown.has_data())));
            replace(&mut self.readings, shown.clone());
            committed.push(Committed {
                shown,
                fresh,
                persist,
                changed,
                log_signed_out,
                log_panicked: false,
            });
        }
        committed
    }

    /// Records what a committed read of `provider` followed. Returns whether it started over.
    fn settle_follow(&mut self, provider: &UsageProvider) -> bool {
        if *provider != UsageProvider::Opencode {
            return false;
        }
        match self.opencode_pending.take() {
            Some(follow) => {
                self.opencode_followed = Some(follow.provider);
                follow.restarted
            }
            None => false,
        }
    }

    /// A provider whose reader panicked has no reading to fold in. It is released, so that the
    /// next refresh reads it, and counted as an attempt, so that the schedule waits its interval
    /// and a reader that always panics is not started again on every tick. What the ring shows is
    /// left as it was, except that a reading past the freshness limit becomes last known.
    fn commit_panicked(&mut self, provider: &UsageProvider, now_sec: u64) -> Committed {
        self.in_flight.retain(|item| item != provider);
        if *provider == UsageProvider::Opencode {
            self.opencode_pending = None;
        }
        self.policy.record(provider, now_sec, None);
        let log_panicked = self.track_panicked(provider, true);
        let previous = self.reading(provider).cloned();
        let shown = previous
            .as_ref()
            .map(|reading| reading.for_display(now_sec))
            .unwrap_or_else(|| self.not_checked(provider, now_sec));
        let changed = previous.is_some() && previous.as_ref() != Some(&shown);
        if changed {
            replace(&mut self.readings, shown.clone());
        }
        Committed {
            shown,
            fresh: false,
            persist: false,
            changed,
            log_signed_out: false,
            log_panicked,
        }
    }

    /// Counts a panicked refresh of `provider`, or ends its streak. Returns whether to log.
    fn track_panicked(&mut self, provider: &UsageProvider, panicked: bool) -> bool {
        let position = self.panicked.iter().position(|(p, _)| p == provider);
        match (position, panicked) {
            (Some(position), true) => self.panicked[position].1.fail("panicked"),
            (None, true) => {
                let mut streak = Streak::once();
                let log = streak.fail("panicked");
                self.panicked.push((provider.clone(), streak));
                log
            }
            (Some(position), false) => {
                self.panicked.remove(position);
                false
            }
            (None, false) => false,
        }
    }

    /// A signed-out provider is read again at doubling intervals, from the background schedule's
    /// five minutes up to the longest backoff; any other answer ends the streak. A click is not
    /// held back, and a click that finds it still signed out leaves the streak as it is.
    /// Returns whether this answer is to be logged.
    fn track_signed_out(
        &mut self,
        provider: &UsageProvider,
        reading: &Reading,
        manual: bool,
    ) -> bool {
        let position = match self.signed_out.iter().position(|(p, _)| p == provider) {
            Some(position) => position,
            None => {
                self.signed_out.push((
                    provider.clone(),
                    Streak::retrying(
                        (USAGE_AUTO_REFRESH_INTERVAL_SEC as i64) * 1_000,
                        (USAGE_MAX_BACKOFF_SEC as i64) * 1_000,
                    ),
                ));
                self.signed_out.len() - 1
            }
        };
        let streak = &mut self.signed_out[position].1;
        let signed_out = reading.state == UsageState::LoginNeeded;
        if signed_out && manual {
            return false;
        }
        let log = signed_out && streak.fail("login_needed");
        if signed_out {
            let hold = u64::try_from(streak.next_delay_ms() / 1_000).unwrap_or(0);
            self.policy.hold(provider, hold);
        } else {
            streak.succeed();
            self.policy.hold(provider, 0);
        }
        log
    }

    fn set_streak(&mut self, provider: &UsageProvider, value: u32) {
        match self.failure_streaks.iter_mut().find(|(p, _)| p == provider) {
            Some((_, streak)) => *streak = value,
            None => self.failure_streaks.push((provider.clone(), value)),
        }
    }

    fn bump_streak(&mut self, provider: &UsageProvider) -> u32 {
        let next = self
            .failure_streaks
            .iter()
            .find(|(p, _)| p == provider)
            .map_or(1, |(_, streak)| streak.saturating_add(1));
        self.set_streak(provider, next);
        next
    }
}

/// Whether `reading` clears the old numbers, also across a restart (contract 10): the account has
/// no active plan. Every other failure keeps them as last known.
fn clears_last_reading(reading: &Reading) -> bool {
    reading.unavailable_reason == Some(UsageUnavailableReason::PlanExpired)
}

/// The failure's reading, or the last good one kept as last known. A current reading survives
/// its first failure unchanged. An expired plan clears the last reading at once.
pub(super) fn kept_or_failed(
    previous: Option<&Reading>,
    failure: Reading,
    streak: u32,
    now_sec: u64,
) -> Reading {
    if clears_last_reading(&failure) {
        return failure;
    }
    match previous.filter(|reading| reading.has_data()) {
        Some(previous) if streak == 1 && previous.for_display(now_sec).state == UsageState::Ok => {
            previous.clone()
        }
        Some(previous) => previous.kept_after_failure(failure.unavailable_reason),
        None => failure,
    }
}

fn replace(readings: &mut Vec<Reading>, replacement: Reading) {
    match readings
        .iter_mut()
        .find(|reading| reading.provider == replacement.provider)
    {
        Some(reading) => *reading = replacement,
        None => readings.push(replacement),
    }
}
