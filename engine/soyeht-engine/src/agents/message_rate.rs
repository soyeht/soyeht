//! The rate of what a pane sends another: `agentMessagesPerWindow` in `agentMessageWindowSec` for
//! each pair, whatever the recipient runs. A pane's problem reports and a chief's opened panes
//! are counted by the same rule, under a key of their own.

use crate::{
    core::Core,
    errors::{self, Result},
};
use soyeht_protocol::limits;
use soyeht_store::agents;

/// The window a request was admitted in, which the transaction that counts it records.
#[derive(Clone, Copy)]
pub(crate) struct Window {
    pub(crate) now_ms: i64,
    pub(crate) since_ms: i64,
}

/// When the window that ends at `now_ms` began.
pub(super) fn window_start(now_ms: i64) -> i64 {
    now_ms.saturating_sub((limits::AGENT_MESSAGE_WINDOW_SEC as i64) * 1000)
}

/// Refuses, in the words of `refusal` and with the time to wait, when `sender` used the window
/// it has for `target`. It counts nothing: `agents::record_message` does, with the change.
pub(crate) fn admit(core: &Core, sender: &str, target: &str, refusal: &str) -> Result<Window> {
    let now_ms = core.now_ms();
    let since_ms = window_start(now_ms);
    let times =
        agents::message_times(&core.store, sender, target, since_ms).map_err(errors::storage)?;
    match retry_after(&times, now_ms) {
        Some(retry_after_sec) => Err(errors::rate_limited(refusal, retry_after_sec)),
        None => Ok(Window { now_ms, since_ms }),
    }
}

/// [`admit`] for a message from a pane to another.
pub(crate) fn admit_message(core: &Core, sender: &str, target: &str) -> Result<Window> {
    admit(
        core,
        sender,
        target,
        "Agent message rate limit reached for this recipient",
    )
}

fn retry_after(times: &[i64], now_ms: i64) -> Option<u32> {
    let mut past = times.iter().copied().filter(|&time| time <= now_ms);
    let oldest = past.next()?;
    if 1 + past.count() < limits::AGENT_MESSAGES_PER_WINDOW {
        return None;
    }
    let window_ms = (limits::AGENT_MESSAGE_WINDOW_SEC as i64) * 1000;
    let wait_ms = oldest
        .saturating_add(window_ms)
        .saturating_sub(now_ms)
        .clamp(1, window_ms);
    Some((wait_ms.saturating_add(999) / 1000).min(u32::MAX as i64) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ports::{Clock, testing::FixedClock};
    use std::collections::BTreeMap;

    #[test]
    fn seventh_message_is_refused_without_consuming_a_slot_and_recovers_after_window() {
        let mut pairs: BTreeMap<(&str, &str), Vec<i64>> = BTreeMap::new();
        let clock = FixedClock(1_000);
        for _ in 0..limits::AGENT_MESSAGES_PER_WINDOW {
            let sent = pairs.entry(("a", "b")).or_default();
            assert_eq!(retry_after(sent, clock.now_ms()), None);
            sent.push(clock.now_ms());
        }
        let sent = pairs.get(&("a", "b")).unwrap();
        assert_eq!(retry_after(sent, clock.now_ms()), Some(60));
        assert_eq!(sent.len(), limits::AGENT_MESSAGES_PER_WINDOW);
        assert_eq!(
            retry_after(pairs.entry(("b", "a")).or_default(), clock.now_ms()),
            None
        );
        let later = FixedClock(clock.now_ms() + (limits::AGENT_MESSAGE_WINDOW_SEC as i64) * 1_000);
        let cutoff = later.now_ms() - (limits::AGENT_MESSAGE_WINDOW_SEC as i64) * 1_000;
        let sent = pairs.get_mut(&("a", "b")).unwrap();
        sent.retain(|time| *time > cutoff);
        assert_eq!(retry_after(sent, later.now_ms()), None);
    }

    #[test]
    fn future_stamps_are_ignored_and_wait_never_exceeds_window() {
        let now = 1_000_000;
        let future = vec![now + 3_600_000; limits::AGENT_MESSAGES_PER_WINDOW];
        assert_eq!(retry_after(&future, now), None);

        let mut mixed = vec![now; limits::AGENT_MESSAGES_PER_WINDOW - 1];
        mixed.push(now + 3_600_000);
        assert_eq!(retry_after(&mixed, now), None);

        let full = vec![now; limits::AGENT_MESSAGES_PER_WINDOW];
        assert_eq!(
            retry_after(&full, now),
            Some(limits::AGENT_MESSAGE_WINDOW_SEC as u32)
        );
    }
}
