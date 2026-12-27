//! The supervisor of an engine handle: connects, tells the application how each connection ended,
//! and decides what waits for a timer and what waits for the person.

use super::{
    Shared, WAIT_SLICE,
    connect::{Ended, Target, run_connection},
    report,
};
use crate::{
    Error,
    autostart::{self, Autostart, Watch},
    device::Credential,
    event::Event,
    reconnect::Backoff,
    session::EventSink,
};
use soyeht_protocol::{
    ErrorKind,
    client_policy::{DEVICE_CONNECTION_LIMIT, RECONNECT_DELAY_MS},
};
use std::{
    path::Path,
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

/// How long a subscribed connection must hold before backoff and autostart reset.
const HEALTHY_CONNECTION: Duration = Duration::from_millis(RECONNECT_DELAY_MS);

pub(super) fn supervise(
    target: &Target,
    client: &str,
    autostart: &Autostart,
    events: &EventSink,
    shared: &Shared,
) {
    let mut backoff = Backoff::default();
    // An engine is started once for each time none answers; a connection that was made allows
    // the next start, so an engine that ends later is started again but a start that fails is
    // not repeated at every retry.
    let mut may_start = true;
    // What an uninstall left before this window began, and whether an engine ever answered it: an
    // uninstall that ends the engine must not be answered by starting it again
    // (`autostart::ensure`).
    let mut watch = Watch::begin(autostart);
    let mut last_end: Option<String> = None;
    while !shared.stopped.load(Ordering::Relaxed) {
        if shared.retired.load(Ordering::Acquire) {
            std::thread::sleep(WAIT_SLICE);
            continue;
        }
        let Ended {
            error: ended,
            route,
            held,
            held_for,
        } = run_connection(target, client, events, shared);
        if held_for.is_some_and(|duration| duration >= HEALTHY_CONNECTION) {
            last_end = None;
        }
        note_connection(held_for, &mut backoff, &mut may_start, &mut watch);
        shared.set(None);
        shared.disarm();
        shared.connected.store(false, Ordering::Relaxed);
        // What ended the connection of a machine being removed is the removal.
        if shared.retired.load(Ordering::Acquire) {
            continue;
        }
        if let Some(end) = &route {
            // A route that ends the same way again and again is told once, and again when the way
            // changes or after a connection was made.
            let reason = end.reason.name();
            if is_news(&mut last_end, reason.clone()) {
                soyeht_platform::log::event("desktop.route_ended", &[("reason", &reason)]);
            }
            if events
                .send_blocking(Event::RouteEnded(end.clone()))
                .is_err()
            {
                return;
            }
        }
        if let Some(held) = &held
            && events.send_blocking(Event::Held(held.clone())).is_err()
        {
            return;
        }
        if events
            .send_blocking(Event::Disconnected(words(&ended)))
            .is_err()
        {
            return;
        }
        if settle_service_change(shared) {
            watch.accept_current();
        }
        // Access the engine refuses is not retried: the person has to pair again.
        if Credential::refused_by(&ended) {
            report(events, &ended);
            return;
        }
        if let (Autostart::On(plan), Target::Local(socket)) = (autostart, target)
            && may_start
            && engine_absent(&ended)
        {
            may_start = false;
            match start_engine(plan, socket, events, shared, &watch) {
                Started::Up => continue,
                Started::Failed => {}
                Started::Gone => return,
            }
        }
        // A route that needs the person, and a held one, wait for them and not for a timer.
        let needs_person = held.is_some()
            || route
                .as_ref()
                .is_some_and(|end| !end.reason.retried_by_timer());
        let delay = (!needs_person).then(|| backoff.next());
        if wait(shared, delay) {
            backoff.reset();
        }
    }
}

/// Whether `reason` differs from the one the route ended with last, which it becomes.
fn is_news(last: &mut Option<String>, reason: String) -> bool {
    let news = last.as_deref() != Some(reason.as_str());
    *last = Some(reason);
    news
}

/// An engine answers: an uninstall that was flagged as the person's own and not yet looked at (the
/// engine was not connected when it ended) is behind this connection, and the next one ending is
/// not it.
pub(super) fn connection_opened(shared: &Shared) {
    shared.service_changed.store(false, Ordering::Relaxed);
    shared.connected.store(true, Ordering::Relaxed);
    shared.again.store(false, Ordering::Relaxed);
    shared.nudged.store(false, Ordering::Relaxed);
}

/// Waits while the person is changing the login service, or until the application stops, and
/// says whether a change ended since the last look.
pub(super) fn settle_service_change(shared: &Shared) -> bool {
    while shared.service_changing.load(Ordering::Relaxed) && !shared.stopped.load(Ordering::Relaxed)
    {
        std::thread::sleep(WAIT_SLICE);
    }
    shared.service_changed.swap(false, Ordering::Relaxed)
}

/// What a finished connection changes: one whose feed was accepted counts as an engine that
/// answered this window, and one that held long enough resets the wait and allows the next start.
pub(super) fn note_connection(
    held_for: Option<Duration>,
    backoff: &mut Backoff,
    may_start: &mut bool,
    watch: &mut Watch,
) {
    let Some(duration) = held_for else {
        return;
    };
    watch.engine_answered();
    if duration >= HEALTHY_CONNECTION {
        backoff.reset();
        *may_start = true;
    }
}

/// What the person is told of a connection that ended: the shared text for a device that holds as
/// many connections as it may, whatever the engine's own words are, else the failure's words.
fn words(ended: &Error) -> String {
    match ended {
        Error::Remote(refusal) if refusal.data.kind == ErrorKind::ConnectionLimitReached => {
            DEVICE_CONNECTION_LIMIT.to_owned()
        }
        _ => ended.to_string(),
    }
}

/// Whether the connection failed because nothing listens at the endpoint.
fn engine_absent(error: &Error) -> bool {
    matches!(
        error,
        Error::Io(error) if matches!(
            error.kind(),
            std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
        )
    )
}

enum Started {
    /// An engine answers.
    Up,
    /// It could not be started; the person was told.
    Failed,
    /// The application is gone or stopping.
    Gone,
}

/// Starts an engine and says so. The start waits for the engine to answer, on this thread: until
/// then there is nothing to connect to.
fn start_engine(
    plan: &autostart::Plan,
    socket: &Path,
    events: &EventSink,
    shared: &Shared,
    watch: &Watch,
) -> Started {
    if events.send_blocking(Event::Starting).is_err() {
        return Started::Gone;
    }
    let stopped = || shared.stopped.load(Ordering::Relaxed);
    let host = autostart::Local {
        plan,
        socket,
        stopped: &stopped,
        watch,
    };
    match autostart::ensure(plan, &host) {
        Ok(()) => {
            soyeht_platform::log::event("desktop.engine_ready", &[]);
            Started::Up
        }
        Err(autostart::StartError::Stopped) => Started::Gone,
        Err(error) => {
            soyeht_platform::log::failure("desktop.engine_start_failed", &error);
            let told = report(events, &error)
                && events
                    .send_blocking(Event::Disconnected(error.to_string()))
                    .is_ok();
            if told { Started::Failed } else { Started::Gone }
        }
    }
}

/// Waits for `delay`, or for the person when there is none, until the application stops the engine
/// or a dial is asked for. True when a dial was asked for, which starts the waits over.
fn wait(shared: &Shared, delay: Option<Duration>) -> bool {
    let deadline = delay.map(|delay| Instant::now() + delay);
    while !shared.stopped.load(Ordering::Relaxed) {
        if shared.again.swap(false, Ordering::Relaxed) {
            return true;
        }
        // A wake shortens a wait for a timer and means nothing to a wait for the person.
        if shared.nudged.swap(false, Ordering::Relaxed) && delay.is_some() {
            return true;
        }
        let slice = match deadline {
            Some(deadline) => {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return false;
                }
                left.min(WAIT_SLICE)
            }
            None => WAIT_SLICE,
        };
        std::thread::sleep(slice);
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_route_that_ends_the_same_way_is_told_once() {
        let mut last = None;
        assert!(is_news(&mut last, "unreachable".into()));
        assert!(!is_news(&mut last, "unreachable".into()));
        assert!(is_news(&mut last, "needs_login".into()));
        last = None;
        assert!(is_news(&mut last, "needs_login".into()));
    }
}
