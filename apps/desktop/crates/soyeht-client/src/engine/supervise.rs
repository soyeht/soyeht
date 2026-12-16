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
use std::{
    path::Path,
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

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
    while !shared.stopped.load(Ordering::Relaxed) {
        let Ended {
            error: ended,
            route,
            held,
        } = run_connection(target, client, events, shared);
        note_connection(
            shared.rpc().is_some(),
            &mut backoff,
            &mut may_start,
            &mut watch,
        );
        shared.set(None);
        if let Some(end) = &route {
            soyeht_platform::log::event("desktop.route_ended", &[("reason", &end.reason.name())]);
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
            .send_blocking(Event::Disconnected(ended.to_string()))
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

/// An engine answers: an uninstall that was flagged as the person's own and not yet looked at (the
/// engine was not connected when it ended) is behind this connection, and the next one ending is
/// not it.
pub(super) fn connection_opened(shared: &Shared) {
    shared.service_changed.store(false, Ordering::Relaxed);
    shared.again.store(false, Ordering::Relaxed);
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

/// What a finished connection changes: one that was made resets the wait, allows the next start
/// of an engine and is an engine that answered this window.
pub(super) fn note_connection(
    made: bool,
    backoff: &mut Backoff,
    may_start: &mut bool,
    watch: &mut Watch,
) {
    if made {
        backoff.reset();
        *may_start = true;
        watch.engine_answered();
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
