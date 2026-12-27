//! System notifications for the requests agents wait on (ADR 0103).
//!
//! The window raises one when an agent of this computer starts waiting for a permission or an
//! answer and the window is not in front, as the Mac does; the rule is `soyeht_client::attention`
//! and its cases are `contracts/vectors/agent-attention.json`. Only this computer's engine raises
//! this computer's notifications, whichever machine is in view (contract 22, section 7). A click on
//! the notification brings the window forward, switches to this computer when another machine is in
//! view, and opens that pane. The system calls block, so each notification has a thread that shows
//! it, waits for the click and reports back to the window.

use crate::{
    alert_locks::AlertLocks,
    destination::Destination,
    os_notify::{self, Outcome, Stop, Toast},
    workbench::Workbench,
};
use gpui::{Context, Window};
use soyeht_client::{
    Connection, State,
    attention::{self, Cursor, Request},
    machines::MachineId,
};
use soyeht_platform::log::{self, Failure};
use std::{
    collections::VecDeque,
    env::VarError,
    mem::replace,
    panic::{AssertUnwindSafe, catch_unwind},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

/// `off` or `0` turns notifications off for this run, for a disposable engine or a test.
const SWITCH: &str = "SOYEHT_NOTIFICATIONS";
/// Waiting requests tracked for a click at once. When all slots are taken by requests that still
/// wait, the oldest gives its slot to the new one.
const LISTENERS: usize = 16;
/// Hard upper bound on live notification threads, for systems where a settled or evicted
/// notification's thread cannot be woken until the system dismisses or expires its toast.
const MAX_THREADS: usize = 64;

/// What the window needs to open when a notification is clicked.
pub(crate) struct Target {
    machine: MachineId,
    workspace_id: String,
    pane_id: String,
    identity: String,
}

/// What a notification's thread tells the window.
pub(crate) enum Report {
    Delivered,
    Failed {
        identity: String,
        error: os_notify::Error,
    },
    Activated(Target),
    Closed(String),
}

/// A waiting notification that still holds one of the [`LISTENERS`] slots.
struct OpenNotification {
    identity: String,
    stop: async_channel::Sender<Stop>,
}

/// Whether the value of [`SWITCH`] leaves notifications on.
fn switch_allows(value: Result<&str, &VarError>) -> bool {
    !matches!(value, Ok("off" | "0"))
}

pub(crate) struct Alerts {
    enabled: bool,
    cursor: Cursor,
    /// Open notifications of waiting requests, oldest first, at most [`LISTENERS`].
    open: VecDeque<OpenNotification>,
    /// Live notification threads, at most [`MAX_THREADS`].
    threads: Arc<AtomicUsize>,
    reports: async_channel::Sender<Report>,
    inbox: Option<async_channel::Receiver<Report>>,
    /// The last request was skipped for want of a thread slot: logged once until one is taken again.
    saturated: bool,
    /// The kind of the failure last logged: a repeat of it is not logged again.
    failing: Option<String>,
    /// Per-profile locks that keep multiple windows of this profile from double-posting.
    locks: AlertLocks,
}

/// One of the [`MAX_THREADS`]: held by a notification's thread, released when the thread ends or
/// unwinds, and when the thread could not be started (the closure that owns it is dropped).
struct ThreadSlot(Arc<AtomicUsize>);

impl ThreadSlot {
    fn take(threads: &Arc<AtomicUsize>) -> Option<Self> {
        if threads.fetch_add(1, Ordering::AcqRel) >= MAX_THREADS {
            threads.fetch_sub(1, Ordering::AcqRel);
            return None;
        }
        Some(Self(threads.clone()))
    }
}

impl Drop for ThreadSlot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Shows the notification and waits for what the person does with it, or for `stop`.
fn show_and_wait(
    toast: &Toast,
    reports: &async_channel::Sender<Report>,
    target: Target,
    stop: async_channel::Receiver<Stop>,
) -> Report {
    // If the request was settled or evicted before the thread even reached `show`, do not post it.
    if !matches!(stop.try_recv(), Err(async_channel::TryRecvError::Empty)) {
        return Report::Closed(target.identity);
    }
    match os_notify::show(toast) {
        Ok(shown) => {
            // The window may be gone by now; the reports then have no reader.
            if reports.send_blocking(Report::Delivered).is_ok()
                && shown.wait(stop) == Outcome::Activated
            {
                Report::Activated(target)
            } else {
                Report::Closed(target.identity)
            }
        }
        Err(error) => Report::Failed {
            identity: target.identity,
            error,
        },
    }
}

impl Alerts {
    pub(crate) fn new() -> Self {
        let (reports, inbox) = async_channel::unbounded();
        Self {
            enabled: attention::ENABLED_BY_DEFAULT
                && switch_allows(std::env::var(SWITCH).as_deref()),
            cursor: Cursor::default(),
            open: VecDeque::new(),
            threads: Arc::default(),
            reports,
            inbox: Some(inbox),
            saturated: false,
            failing: None,
            locks: AlertLocks::new(None),
        }
    }

    pub(crate) fn set_folder(&mut self, folder: Option<PathBuf>) {
        self.locks = AlertLocks::new(folder);
    }

    /// Whether this skip is the first since a thread slot was last taken: the one that is logged.
    fn first_skip(&mut self) -> bool {
        !replace(&mut self.saturated, true)
    }

    /// Withdraws any open notification whose request is in `settled` and frees its slot.
    fn withdraw(&mut self, settled: &[String]) {
        let mut i = 0;
        while i < self.open.len() {
            if settled.iter().any(|id| id == &self.open[i].identity) {
                if let Some(entry) = self.open.remove(i) {
                    // ignored: the thread may have already exited
                    let _ = entry.stop.try_send(Stop::Withdraw);
                }
            } else {
                i += 1;
            }
        }
    }

    /// Removes `identity` from the open list, returning whether it still held a slot.
    fn take_open(&mut self, identity: &str) -> bool {
        if let Some(pos) = self
            .open
            .iter()
            .position(|entry| entry.identity == identity)
        {
            self.open.remove(pos);
            true
        } else {
            false
        }
    }

    /// Records a newly shown notification, giving it the oldest slot when [`LISTENERS`] are taken.
    fn track(&mut self, identity: String, stop: async_channel::Sender<Stop>) {
        if self.open.len() >= LISTENERS
            && let Some(oldest) = self.open.pop_front()
        {
            // ignored: the thread may have already exited
            let _ = oldest.stop.try_send(Stop::Detach);
        }
        self.open.push_back(OpenNotification { identity, stop });
    }

    /// Shows `request` on a thread of its own, which reports what became of it.
    fn post(&mut self, machine: MachineId, request: &Request, workspace_name: Option<&str>) {
        let Some(slot) = ThreadSlot::take(&self.threads) else {
            // A notification skipped here is lost, not deferred: the cursor has seen it.
            if self.first_skip() {
                log::event(
                    "desktop.notification_skipped",
                    &[("reason", "too_many_open")],
                );
            }
            return;
        };
        self.saturated = false;
        let body = attention::body(&request.pane_name, workspace_name);
        let identity = request.identity();
        let target = Target {
            machine,
            workspace_id: request.workspace_id.clone(),
            pane_id: request.pane_id.clone(),
            identity: identity.clone(),
        };
        let (stop_tx, stop_rx) = async_channel::bounded(1);
        let reports = self.reports.clone();
        let thread_identity = identity.clone();
        let spawned = std::thread::Builder::new()
            .name("soyeht-notification".to_owned())
            .spawn(move || {
                let toast = Toast {
                    title: attention::TITLE,
                    body: &body,
                };
                // A panic of the system call (a bus that drops mid-wait) is a failure to show, and
                // the slot is released either way.
                let report = catch_unwind(AssertUnwindSafe(|| {
                    show_and_wait(&toast, &reports, target, stop_rx)
                }))
                .unwrap_or(Report::Failed {
                    identity: thread_identity,
                    error: os_notify::Error::Unavailable,
                });
                drop(slot);
                // Nothing is left to tell once the window is gone.
                drop(reports.send_blocking(report));
            });
        match spawned {
            Ok(_) => self.track(identity, stop_tx),
            Err(error) => log::failure("desktop.notification_thread_failed", &error),
        }
    }

    /// Logs a failure when its kind differs from the last one, and the recovery after a failure.
    fn note(&mut self, report: &Report) {
        match report {
            Report::Failed { error, .. } => {
                let kind = error.failure_kind();
                if self.failing.as_deref() != Some(kind.as_str()) {
                    log::failure("desktop.notification_failed", error);
                    self.failing = Some(kind);
                }
            }
            Report::Delivered if self.failing.take().is_some() => {
                log::event("desktop.notification_recovered", &[]);
            }
            _ => {}
        }
    }
}

impl Workbench {
    /// The replica of `machine`, whether it is in view or parked.
    fn state_of(&self, machine: &MachineId) -> Option<&State> {
        if self.machines.in_view() == machine {
            Some(&self.state)
        } else {
            self.machines.parked_state(machine)
        }
    }

    /// Raises a notification for each request of this computer's engine that is new when the
    /// window is not in front, and withdraws notifications whose requests were settled.
    pub(crate) fn raise_alerts(&mut self, cx: &mut Context<Self>) {
        let Some((connected, attention)) = self
            .state_of(&MachineId::local())
            .map(|local| (local.connection == Connection::Connected, local.attention()))
        else {
            return;
        };
        let (new, settled) = self.alerts.cursor.update(&attention, connected);
        if !settled.is_empty() {
            self.alerts.withdraw(&settled);
        }
        if new.is_empty()
            || !attention::should_post(self.alerts.enabled, cx.active_window().is_some())
            || !self.alerts.locks.may_post()
        {
            return;
        }
        let items: Vec<(Request, Option<String>)> = new
            .into_iter()
            .map(|request| {
                let workspace = self
                    .state_of(&MachineId::local())
                    .and_then(|local| local.workspace(&request.workspace_id))
                    .map(|workspace| workspace.name.clone());
                (request, workspace)
            })
            .collect();
        for (request, workspace) in &items {
            self.alerts
                .post(MachineId::local(), request, workspace.as_deref());
        }
    }

    /// Starts reading what the notifications' threads report. The window calls it once, when it
    /// opens: a click needs the window to bring forward.
    pub(crate) fn listen_for_alerts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(inbox) = self.alerts.inbox.take() else {
            return;
        };
        cx.observe_window_activation(window, |this, window, _| {
            this.alerts.locks.set_active(window.is_window_active());
        })
        .detach();
        self.alerts.locks.set_active(window.is_window_active());
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(report) = inbox.recv().await {
                let handled = this.update_in(cx, |this, window, cx| {
                    this.alerts.note(&report);
                    match report {
                        Report::Delivered => {}
                        Report::Failed { identity, .. } | Report::Closed(identity) => {
                            this.alerts.take_open(&identity);
                        }
                        Report::Activated(target) => {
                            if this.alerts.take_open(&target.identity) {
                                this.open_alerted_pane(&target, window, cx);
                            }
                        }
                    }
                });
                if handled.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// A notification was clicked: brings the window forward, switches to its machine first when
    /// another machine is in view, and opens the pane if its request is still waiting.
    fn open_alerted_pane(&mut self, target: &Target, window: &mut Window, cx: &mut Context<Self>) {
        let pending = self.state_of(&target.machine).is_some_and(|state| {
            attention::is_pending(
                &state.attention(),
                &target.workspace_id,
                &target.pane_id,
                &target.identity,
            )
        });
        // A click on a notification whose request was answered meanwhile opens nothing. The line
        // tells a click that did nothing from one that never arrived.
        log::event(
            "desktop.notification_clicked",
            &[("pending", if pending { "true" } else { "false" })],
        );
        if !pending {
            return;
        }
        if self.machines.in_view() != &target.machine {
            crate::workbench::machines::switch(self, &target.machine, cx);
        }
        if self.machines.in_view() != &target.machine
            || !attention::is_pending(
                &self.state.attention(),
                &target.workspace_id,
                &target.pane_id,
                &target.identity,
            )
        {
            return;
        }
        self.close_menu(cx);
        self.select_destination(Destination::Agents, cx);
        self.focus_pane(&target.pane_id, window, cx);
        window.activate_window();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::os_notify::Error;

    #[test]
    fn only_off_or_zero_turns_them_off() {
        assert!(switch_allows(Err(&VarError::NotPresent)));
        assert!(switch_allows(Ok("on")));
        assert!(!switch_allows(Ok("off")));
        assert!(!switch_allows(Ok("0")));
    }

    #[test]
    fn a_repeated_failure_is_remembered_once_and_a_delivery_ends_it() {
        let mut alerts = Alerts::new();
        for (error, kind) in [
            (Error::Unavailable, "unavailable"),
            (Error::Unavailable, "unavailable"),
            (Error::Unsupported, "unsupported"),
        ] {
            let identity = "p:1:r".into();
            alerts.note(&Report::Failed { identity, error });
            assert_eq!(alerts.failing.as_deref(), Some(kind));
        }
        alerts.note(&Report::Delivered);
        assert_eq!(alerts.failing, None);
    }

    fn request() -> Request {
        Request {
            request_id: "r".into(),
            pane_id: "p".into(),
            workspace_id: "w".into(),
            pane_name: "Reviewer".into(),
            generation: 1,
        }
    }

    #[test]
    fn no_more_than_the_thread_limit_are_spawned_at_once() {
        let mut alerts = Alerts::new();
        alerts.threads.store(MAX_THREADS, Ordering::Release);
        alerts.post(MachineId::local(), &request(), Some("soyeht"));
        assert_eq!(alerts.threads.load(Ordering::Acquire), MAX_THREADS);
        assert!(alerts.saturated);
    }

    #[test]
    fn settling_withdraws_the_notification_and_frees_its_slot() {
        let mut alerts = Alerts::new();
        let (tx1, rx1) = async_channel::bounded(1);
        let (tx2, rx2) = async_channel::bounded(1);
        alerts.track("p:1:a".into(), tx1);
        alerts.track("p:1:b".into(), tx2);
        assert_eq!(alerts.open.len(), 2);

        alerts.withdraw(&["p:1:a".into()]);
        assert_eq!(alerts.open.len(), 1);
        assert_eq!(rx1.try_recv(), Ok(Stop::Withdraw));
        assert!(rx2.try_recv().is_err());
        assert!(!alerts.take_open("p:1:a"));
        assert!(alerts.take_open("p:1:b"));
    }

    #[test]
    fn when_all_slots_are_taken_the_oldest_gives_its_slot_to_the_new_one() {
        let mut alerts = Alerts::new();
        let mut receivers = Vec::new();
        for i in 0..LISTENERS {
            let (tx, rx) = async_channel::bounded(1);
            alerts.track(format!("p:1:r{i}"), tx);
            receivers.push(rx);
        }
        assert_eq!(alerts.open.len(), LISTENERS);

        let (tx_new, _rx_new) = async_channel::bounded(1);
        alerts.track("p:1:newest".into(), tx_new);
        assert_eq!(alerts.open.len(), LISTENERS);
        assert_eq!(receivers[0].try_recv(), Ok(Stop::Detach));
        assert!(receivers[1].try_recv().is_err());
        // A later click on the evicted notification does nothing.
        assert!(!alerts.take_open("p:1:r0"));
        assert!(alerts.take_open("p:1:newest"));
    }

    #[test]
    fn a_thread_slot_is_released_when_its_holder_ends_or_panics() {
        let threads = Arc::new(AtomicUsize::new(0));
        let slot = ThreadSlot::take(&threads).unwrap();
        assert_eq!(threads.load(Ordering::Acquire), 1);
        drop(slot);
        assert_eq!(threads.load(Ordering::Acquire), 0);
        let panicked = catch_unwind(AssertUnwindSafe(|| {
            let _slot = ThreadSlot::take(&threads).unwrap();
            panic!("the system call panics");
        }));
        assert!(panicked.is_err());
        assert_eq!(threads.load(Ordering::Acquire), 0);
        let held: Vec<ThreadSlot> = (0..MAX_THREADS)
            .filter_map(|_| ThreadSlot::take(&threads))
            .collect();
        assert_eq!(held.len(), MAX_THREADS);
        assert!(ThreadSlot::take(&threads).is_none());
        assert_eq!(threads.load(Ordering::Acquire), MAX_THREADS);
    }

    /// A system without notifications reports at once, so the thread's whole life can be seen.
    #[cfg(not(any(target_os = "linux", windows)))]
    #[test]
    fn the_slot_is_free_again_after_a_thread_reports_a_failure() {
        let mut alerts = Alerts::new();
        let inbox = alerts.inbox.take().unwrap();
        alerts.post(MachineId::local(), &request(), Some("soyeht"));
        let report = inbox.recv_blocking().unwrap();
        assert!(matches!(
            report,
            Report::Failed {
                error: os_notify::Error::Unsupported,
                ..
            }
        ));
        assert_eq!(alerts.threads.load(Ordering::Acquire), 0);
    }

    #[test]
    fn a_skip_is_logged_once_until_a_slot_is_taken_again() {
        let mut alerts = Alerts::new();
        assert!(alerts.first_skip());
        assert!(!alerts.first_skip());
        assert!(!alerts.first_skip());
    }

    #[gpui::test]
    fn local_requests_update_alerts_while_remote_is_in_view_and_click_switches_back(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::workbench::machines::testing::{draw, snapshot, tell_local, window};
        use serde_json::json;
        use soyeht_client::Event;
        use soyeht_protocol::EventName;

        let workbench = window(cx, true);
        let visual = draw(cx, &workbench);
        let local_permission = Event::Notification {
            name: EventName::PanePermissionRequested,
            params: json!({
                "eventId": "1",
                "at": "now",
                "paneId": "t",
                "generation": 1,
                "requestId": "perm-1",
                "promptId": "prompt",
                "title": "Run tool",
                "detail": "",
                "options": [],
                "expiresAt": "later"
            }),
        };

        workbench.update(visual, |this, cx| {
            // Do not show any real OS notification in tests.
            this.alerts.enabled = false;
            assert!(!this.machines.in_view_is_local());
            // Seed the local engine while the remote machine is in view.
            tell_local(this, vec![Event::Connected(snapshot("agent"))], cx);
            // A new local request arrives while the remote machine is still in view.
            tell_local(this, vec![local_permission], cx);
            let local_requests = this.state_of(&MachineId::local()).unwrap().attention();
            assert_eq!(local_requests.len(), 1);
            assert_eq!(local_requests[0].identity(), "t:1:perm-1");
        });

        // Clicking a notification for a settled request does not switch away from the remote machine.
        visual.update(|window, cx| {
            workbench.update(cx, |this, cx| {
                let of = |identity: &str| Target {
                    machine: MachineId::local(),
                    workspace_id: "w".into(),
                    pane_id: "t".into(),
                    identity: identity.into(),
                };
                this.open_alerted_pane(&of("t:1:other"), window, cx);
                assert!(!this.machines.in_view_is_local());

                // Clicking the pending local notification switches to this computer and focuses the pane.
                this.open_alerted_pane(&of("t:1:perm-1"), window, cx);
                assert!(this.machines.in_view_is_local());
                assert_eq!(this.destination, Destination::Agents);
            });
        });
    }
}
