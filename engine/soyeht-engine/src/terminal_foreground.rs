//! Which harness a terminal pane runs (ADR 0165, slice 2).
//!
//! A terminal pane has a harness when the foreground program of its terminal is one the engine
//! knows (the table of [`harnesses`]). The supervisor reports the programs
//! (`Foreground`), [`harnesses`] tells which is a harness, and its version is what the install path
//! says, or the manifest of the npm package it is a file of ([`package`]). No program is ever run to
//! ask. The result is `Pane.terminalHarness`, which `agent.list` also reads to list the pane.
//!
//! **When a pane is read.** Never on a period, for every live terminal. A pane is read on demand
//! (`agent.list`, and an `agent.message` that may be for a terminal, read them all unless the last
//! read is younger than [`FRESH_MS`]) and, while an app watches or the computer is kept awake only
//! while an agent works, when the pane has printed since its last read, which a change of the
//! foreground program always does; those reads are coalesced on a slow tick ([`INTERVAL_MS`]). An
//! idle shell costs nothing. A pane that holds a report of its harness's state is read when it
//! prints also with neither: the foreground is what ends a report (`terminal_status`).
//!
//! Nothing here holds the Core lock across the supervisor (ADR 0079). A scan is a background job
//! that asks the supervisor and matches what it answers; its result is applied under the lock.
//! `agent.list` never fails or waits for the sake of a terminal: when a scan cannot run or fails
//! it answers with what is known.

mod harnesses;
mod package;
mod shared_server;
mod shell;

pub(crate) use harnesses::System;

use crate::{
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
    model::StoredPane,
    offload::Offload,
    rendered_view,
    supervisor_handle::Supervisor,
    terminal_inbox, terminal_status,
    tick_due::{Next, within_ms},
};
use package::{Packaged, Process, Versions};
pub(crate) use shared_server::{SharedBy, shared_server, without_shared_server};
use soyeht_protocol::{Pane, PaneMode, PaneState, TerminalHarness};
use soyeht_ptyd::wire::{MAX_FOREGROUND, Program, Request, Response};
use std::{cell::OnceCell, collections::BTreeSet, ops::Bound, time::Duration};

/// The shortest time between two coalesced scans while an app watches.
const INTERVAL_MS: i64 = 2_000;
/// How recent a scan is good enough to answer `agent.list` with no new one.
const FRESH_MS: i64 = 1_000;
/// How long a request waits for a scan: the supervisor's answer.
const SCAN_TIMEOUT: Duration = Duration::from_secs(20);
/// The background job of the coalesced scan.
const SCAN_JOB: &str = "terminal.foreground";
/// The log event of a scan that failed on a request for `agent.list`.
const SCAN_FAILED: &str = "engine.foreground_scan_failed";

/// What the tick remembers of the scans.
#[derive(Default)]
pub(crate) struct Service {
    /// When the last coalesced scan started, in the engine's clock.
    started_ms: Option<i64>,
    /// The number of the newest scan that started.
    newest: u64,
    /// When the last scan that left no pane that printed unread started.
    scanned: Option<i64>,
    /// The terminal panes that printed since they were last read.
    printed: BTreeSet<String>,
    /// The pane the last scan with no room for all ended at: the next one starts after it.
    last: String,
    /// The versions that manifests said, by process.
    versions: Versions,
    /// The shell behind each terminal pane and its probed version (contract 29, H10).
    shells: shell::Shells,
}

impl Service {
    /// Notes that pane `id` printed, so its foreground may have changed.
    pub(crate) fn note_output(&mut self, id: &str) {
        self.printed.insert(id.to_owned());
    }

    /// Pane `id` was closed.
    pub(crate) fn forget(&mut self, id: &str) {
        self.printed.remove(id);
        self.versions.forget(id);
        self.shells.forget(id);
    }
}

/// A terminal pane to ask the supervisor about.
pub(crate) struct Target {
    pane_id: String,
    instance_id: String,
}

/// What a scan asks, with the supervisor link it asks on.
pub(crate) struct Scan {
    /// Its place among the scans and the reports of the harnesses, in the order they came.
    number: u64,
    /// When the scan started, in the engine's clock.
    started_ms: i64,
    /// Whether it leaves no pane that printed unread, so that every harness is known after it.
    whole: bool,
    supervisor: Supervisor,
    targets: Vec<Target>,
    /// Candidate shells (`(path, name)`) to probe off the Core lock during this scan.
    shells_to_probe: Vec<(String, String)>,
}

/// The process of a known harness that has the foreground of a terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Front {
    pub(crate) pid: u32,
    /// The name the harness gives itself when it reports its state, if it was seen to.
    pub(crate) reports_as: Option<&'static str>,
    /// Whether it reports only when the terminal answers its question first (ADR 0211).
    pub(crate) asks_first: bool,
    /// Whether a shell or launcher in the foreground group sits above this harness.
    pub(crate) through_shell: bool,
}

/// Whether typing into a hand-started `harness_id` is enabled on `system`.
pub(crate) fn hand_started_enabled(harness_id: &str, system: System) -> bool {
    harnesses::hand_started_enabled(harness_id, system)
}

/// Records the shell process Soyeht started for `pane_id`.
pub(crate) fn note_shell(core: &mut Core, pane_id: &str, instance_id: &str, argv0: Option<&str>) {
    core.foreground_mut()
        .shells
        .note(pane_id, instance_id, argv0);
}

/// Whether `pane_id` runs a shell listed in H10 with a verified version.
pub(crate) fn shell_verified(core: &Core, pane_id: &str) -> bool {
    let Some(instance_id) = core
        .panes
        .get(pane_id)
        .and_then(|running| running.stored.instance_id.as_deref())
    else {
        return false;
    };
    core.foreground().shells.is_verified(pane_id, instance_id)
}

/// Attaches any unprobed candidate shells of `scan`'s targets so they are probed off the lock.
pub(crate) fn attach_shell_probes(core: &Core, scan: &mut Scan) {
    let ids = scan.targets.iter().map(|target| target.pane_id.as_str());
    scan.shells_to_probe = core.foreground().shells.unprobed_for(ids);
}

#[cfg(test)]
pub(crate) fn set_shell_for_test(
    core: &mut Core,
    pane_id: &str,
    path: &str,
    version: Option<(u32, u32)>,
) {
    let instance_id = core.panes[pane_id].stored.instance_id.clone().unwrap();
    core.foreground_mut()
        .shells
        .set_for_test(pane_id, &instance_id, path, version);
}

/// Whether `app` is the name a known harness gives itself in the reports of its state.
pub(crate) fn is_a_reporter(app: &str) -> bool {
    harnesses::KNOWN
        .iter()
        .any(|known| known.reports_as == Some(app))
}

/// What the supervisor and the table said of one pane.
struct Found {
    pane_id: String,
    instance_id: String,
    harness: Option<(TerminalHarness, Front)>,
    /// The harness as a file of an npm package, when its path carries no version.
    packaged: Option<Packaged>,
}

/// What a scan read.
pub(crate) struct Scanned {
    number: u64,
    started_ms: i64,
    whole: bool,
    found: Vec<Found>,
    /// Panes whose programs were truncated or omitted for room and still need a scan.
    retry: Vec<String>,
    /// The last pane the supervisor answered for, so rotation moves past a pane that filled room.
    last_answered: Option<String>,
    /// Shell versions probed off the Core lock during this scan.
    probed_shells: Vec<(String, Option<(u32, u32)>)>,
}

impl Scanned {
    /// The harness in front of the terminal, for a scan of one.
    pub(crate) fn only_front(&self) -> Option<Front> {
        let [Found { harness, .. }] = self.found.as_slice() else {
            return None;
        };
        harness.as_ref().map(|(_, front)| *front)
    }
}

impl Scan {
    /// The supervisor link this scan calls on.
    pub(crate) fn supervisor(&self) -> Supervisor {
        self.supervisor.clone()
    }

    /// Asks the supervisor and matches the programs it reports. It runs with no lock. A pane the
    /// supervisor does not answer for keeps what it had: the supervisor could not read it, which
    /// does not say the harness left. It waits for the supervisor, and for the shells it is to ask
    /// their version; one that only a manifest says is read by a job of its own, once the scan is
    /// applied ([`package`]).
    pub(crate) fn run(self) -> Result<Scanned> {
        let instance_ids = self
            .targets
            .iter()
            .map(|target| target.instance_id.clone())
            .collect();
        let Response::Foregrounds(answers) =
            self.supervisor.call(Request::Foreground { instance_ids })?
        else {
            return Err(errors::ptyd_unavailable("Invalid foreground response"));
        };
        // The person's `PATH` is asked for once, and only when a program needs it to be told.
        let path = OnceCell::new();
        let on_path = |folder: &str| {
            path.get_or_init(person_path_folders)
                .iter()
                .any(|listed| listed == folder)
        };
        let last_answered_idx = self.targets.iter().rposition(|target| {
            answers
                .iter()
                .any(|answer| answer.instance_id == target.instance_id)
        });
        let any_truncated = answers.iter().any(|answer| answer.truncated);
        let mut found = Vec::new();
        let mut retry = Vec::new();
        for (index, target) in self.targets.iter().enumerate() {
            let Some(answer) = answers
                .iter()
                .find(|answer| answer.instance_id == target.instance_id)
            else {
                // Absent after a truncated pane: it may have been omitted for room, not gone.
                if any_truncated && last_answered_idx.is_some_and(|last| index > last) {
                    retry.push(target.pane_id.clone());
                }
                continue;
            };
            let (harness, packaged) = harness_of(&answer.programs, &on_path).unzip();
            // Programs were left out for want of room: none shown does not say none runs, so the
            // pane keeps what it had and keeps its mark for the next scan.
            if answer.truncated && harness.is_none() {
                retry.push(target.pane_id.clone());
                continue;
            }
            found.push(Found {
                pane_id: target.pane_id.clone(),
                instance_id: target.instance_id.clone(),
                harness,
                packaged: packaged.flatten(),
            });
        }
        let last_answered = last_answered_idx.map(|idx| self.targets[idx].pane_id.clone());
        let probed_shells = shell::probe(&self.shells_to_probe);
        Ok(Scanned {
            number: self.number,
            started_ms: self.started_ms,
            whole: self.whole,
            found,
            retry,
            last_answered,
            probed_shells,
        })
    }
}

/// Whether the scan can name a harness, for the tests of the table of what a pane can start.
#[cfg(test)]
pub(crate) fn knows(harness: &str) -> bool {
    harnesses::KNOWN.iter().any(|known| known.id == harness)
}

/// The folders of the person's `PATH`, as the matcher compares them.
fn person_path_folders() -> Vec<String> {
    std::env::split_paths(&crate::agents::environment::launch_path())
        .map(|folder| harnesses::folders(&folder.to_string_lossy()))
        .collect()
}

/// The harness the programs of a terminal hold, with the version its path carries and its process, if
/// they hold one; and the npm package that says the version when the path does not.
fn harness_of(
    programs: &[Program],
    on_path: &dyn Fn(&str) -> bool,
) -> Option<((TerminalHarness, Front), Option<Packaged>)> {
    let matched = harnesses::pick(programs, on_path)?;
    let harness = TerminalHarness {
        id: matched.known.id.into(),
        name: matched.known.name().into(),
        version: matched.version(),
    };
    let front = Front {
        pid: matched.program.pid,
        reports_as: matched.known.reports_as,
        asks_first: matched.known.asks_first,
        through_shell: matched.through_shell,
    };
    let packaged = harness.version.is_none().then(|| matched.packaged());
    Some(((harness, front), packaged.flatten()))
}

impl Core {
    /// A terminal a person may start a harness in. A sign-in terminal runs a program Soyeht
    /// started for its agent.
    fn is_plain_terminal(&self, id: &str, stored: &StoredPane) -> bool {
        !stored.closed
            && stored.pane.mode == PaneMode::Terminal
            && !self.agents.has(id)
            && !self.agents.is_login_terminal(id)
    }

    /// The running process of a live plain terminal pane.
    fn live_terminal<'a>(&self, id: &str, stored: &'a StoredPane) -> Option<&'a str> {
        if self.is_plain_terminal(id, stored) && stored.pane.state != PaneState::Dead {
            stored.instance_id.as_deref()
        } else {
            None
        }
    }

    /// Whether a scan can ask about the pane.
    fn can_be_read(&self, id: &str) -> bool {
        self.panes
            .get(id)
            .and_then(|running| self.live_terminal(id, &running.stored))
            .is_some()
    }

    /// Selects up to [`MAX_FOREGROUND`] live terminal panes in rotated order starting after the
    /// last scanned pane, clears dead/unstarted harnesses, and reports whether more remained.
    fn select_targets(&mut self, only: Option<&BTreeSet<String>>) -> Result<(Vec<Target>, bool)> {
        let last = self.foreground().last.clone();
        let after = self
            .panes
            .range::<str, _>((Bound::Excluded(last.as_str()), Bound::Unbounded));
        let before = self
            .panes
            .range::<str, _>((Bound::Unbounded, Bound::Included(last.as_str())));
        let mut targets = Vec::new();
        let mut gone = Vec::new();
        let mut capped = false;
        for (id, running) in after.chain(before) {
            let stored = &running.stored;
            if !self.is_plain_terminal(id, stored) {
                continue;
            }
            match self.live_terminal(id, stored) {
                Some(instance_id) => {
                    if only.is_none_or(|only| only.contains(id)) {
                        if targets.len() < MAX_FOREGROUND {
                            targets.push(Target {
                                pane_id: id.clone(),
                                instance_id: instance_id.to_owned(),
                            });
                        } else {
                            capped = true;
                        }
                    }
                }
                None if stored.pane.terminal_harness.is_some() => gone.push(id.clone()),
                None => {}
            }
        }
        // A process that ended, or a pane restored with the harness of its last run, is a plain
        // terminal until a scan says otherwise.
        for id in gone {
            self.set_terminal_harness(&id, None)?;
        }
        if let Some(asked) = targets.last().filter(|_| capped) {
            self.foreground_mut().last = asked.pane_id.clone();
        }
        Ok((targets, capped))
    }

    /// The terminal panes a scan asks the supervisor about (only those in `only`, when given), and
    /// the panes that keep a harness after their process ended, which are cleared with no
    /// question. A sign-in terminal runs a program Soyeht started for its agent, never a harness
    /// the person chose, so it is not asked about.
    pub(crate) fn foreground_targets(
        &mut self,
        only: Option<&BTreeSet<String>>,
    ) -> Result<Vec<Target>> {
        Ok(self.select_targets(only)?.0)
    }

    /// A scan of `targets`, or `None` when the supervisor that is running does not list the
    /// `foreground` feature (it was started before this engine): the terminals then have no
    /// harness, and the engine asks nothing it cannot answer.
    pub(crate) fn start_scan(&mut self, targets: Vec<Target>, whole: bool) -> Result<Option<Scan>> {
        let supervisor = self.supervisor()?;
        if !supervisor.reports_foreground() {
            return Ok(None);
        }
        // The marks of what is about to be read go now, not when the answer is applied: output
        // that arrives while the scan is in flight is a mark for the next one.
        let number = self.terminal_status_mut().number_read();
        let foreground = self.foreground_mut();
        foreground.newest = number;
        for target in &targets {
            foreground.printed.remove(&target.pane_id);
        }
        Ok(Some(Scan {
            number,
            started_ms: self.now_ms(),
            whole,
            supervisor,
            targets,
            shells_to_probe: Vec::new(),
        }))
    }

    /// Notes again that these panes printed, for a scan that did not read them.
    fn remark(&mut self, ids: &[String]) {
        for id in ids {
            self.foreground_mut().note_output(id);
        }
    }

    /// Whether the panes are read as they print: an app subscribed to events watches them, or
    /// the computer is kept awake only while an agent works (contract 27) and a harness in a
    /// terminal would make a difference, which has to be known with every window closed.
    fn watched(&self) -> bool {
        self.host.power.scans_terminals() || self.clients.values().any(|client| client.events)
    }

    /// The panes that printed since they were read and are to be read: all of them while the
    /// panes are watched, else the ones that hold a report of their harness's state.
    fn panes_to_read(&self) -> impl Iterator<Item = &String> {
        let watched = self.watched();
        let printed = self.foreground().printed.iter();
        printed.filter(move |id| watched || self.terminal_status().needs_read(id))
    }

    /// The tick's scan: reads the panes that are to be read, at most once per [`INTERVAL_MS`].
    pub(crate) fn advance_foreground(&mut self) -> Result<()> {
        let now = self.now_ms();
        let paced = self
            .foreground()
            .started_ms
            .is_some_and(|at| within_ms(now, at, INTERVAL_MS));
        if paced || self.background.is_active(SCAN_JOB) {
            return Ok(());
        }
        let printed: BTreeSet<String> = self.panes_to_read().cloned().collect();
        if printed.is_empty() {
            return Ok(());
        }
        self.foreground_mut().started_ms = Some(now);
        let (targets, capped) = self.select_targets(Some(&printed))?;
        let whole = !capped && printed == self.foreground().printed;
        // Drop marks of panes that cannot be read; panes left out only for MAX_FOREGROUND keep
        // their mark for the next scan.
        let drop: Vec<String> = printed
            .iter()
            .filter(|id| !self.can_be_read(id))
            .cloned()
            .collect();
        for id in drop {
            self.foreground_mut().printed.remove(&id);
        }
        if targets.is_empty() {
            return Ok(());
        }
        let ids: Vec<String> = targets
            .iter()
            .map(|target| target.pane_id.clone())
            .collect();
        let Some(mut scan) = self.start_scan(targets, whole)? else {
            // A supervisor that cannot be asked will not be asked: nothing is kept for it.
            self.foreground_mut().printed.clear();
            return Ok(());
        };
        if ids
            .iter()
            .any(|id| rendered_view::inbox::has_waiting(self, id))
        {
            attach_shell_probes(self, &mut scan);
        }
        let used = scan.supervisor.clone();
        self.spawn_background(
            SCAN_JOB.into(),
            move || scan.run(),
            move |core, scanned| core.finish_foreground(&used, scanned, &ids),
        )
    }

    /// When the tick must run for the scan: while a pane is to be read.
    pub(crate) fn foreground_due(&self, next: &mut Next, now: i64) {
        // Not while a scan is in flight: its deadline is past, and the tick would spin until the
        // supervisor answers. The tick runs when the answer is applied.
        if !self.background.is_active(SCAN_JOB) && self.panes_to_read().next().is_some() {
            next.after_ms(now, self.foreground().started_ms, INTERVAL_MS);
        }
    }

    /// Puts a scan's findings into the panes, for each that is still the process it read. A scan
    /// that failed, or that ran on a link that was replaced meanwhile, read nothing: the panes it
    /// was for (`ids`) are marked again so the next scan reads them.
    pub(crate) fn finish_foreground(
        &mut self,
        used: &Supervisor,
        scanned: Result<Scanned>,
        ids: &[String],
    ) -> Result<()> {
        let Scanned {
            number,
            started_ms,
            whole,
            found,
            retry,
            last_answered,
            probed_shells,
        } = match self.settle_if_current(used, scanned) {
            Ok(Some(scanned)) => scanned,
            other => {
                self.remark(ids);
                return other.map(|_| ());
            }
        };
        let probed_paths: BTreeSet<String> = probed_shells.iter().map(|(p, _)| p.clone()).collect();
        let probed = !probed_paths.is_empty();
        if probed {
            self.foreground_mut().shells.record_probed(probed_shells);
        }
        if !retry.is_empty() {
            self.remark(&retry);
            if let Some(last) = last_answered {
                self.foreground_mut().last = last;
            }
        }
        let foreground = self.foreground();
        // A terminal of this scan that prints on was read; one outside it may run another program.
        let missed = foreground
            .printed
            .iter()
            .any(|id| !ids.contains(id) && self.can_be_read(id));
        // One that started later took marks this one knows nothing of.
        if whole && retry.is_empty() && !missed && foreground.newest == number {
            self.foreground_mut().scanned = Some(started_ms);
        }
        let mut notified = BTreeSet::new();
        for Found {
            pane_id,
            instance_id,
            harness,
            packaged,
        } in found
        {
            let current = self.panes.get(&pane_id).is_some_and(|running| {
                self.live_terminal(&pane_id, &running.stored) == Some(instance_id.as_str())
            });
            if !current {
                continue;
            }
            let (harness, front) = harness.unzip();
            // The answer of a scan that a later one overtook is out of date.
            if !terminal_status::is_current_read(self, &pane_id, &instance_id, number) {
                continue;
            }
            let packaged = packaged.map(|packaged| Process::new(&instance_id, packaged));
            let known = self.foreground_mut().versions.seen(&pane_id, packaged);
            let harness = harness.map(|harness| TerminalHarness {
                version: harness.version.or(known),
                ..harness
            });
            let harness_changed = self.save_terminal_harness(&pane_id, harness)?;
            let before = terminal_status::live_report(self, &pane_id);
            terminal_status::take_front(self, &pane_id, &instance_id, number, front)?;
            package::read_version(self, &pane_id);
            // A waiting message asks for the harness, its report and its shell: all are known.
            let report_changed = terminal_status::live_report(self, &pane_id) != before;
            if harness_changed || probed || report_changed {
                rendered_view::inbox::reported(self, &pane_id);
                terminal_inbox::reason_changed(self, &pane_id);
                notified.insert(pane_id);
            }
        }
        if !probed_paths.is_empty() {
            let wake: Vec<String> = self
                .panes
                .iter()
                .filter(|(id, running)| {
                    let shells = &self.foreground().shells;
                    !notified.contains(id.as_str())
                        && self.live_terminal(id, &running.stored).is_some()
                        && rendered_view::inbox::has_waiting(self, id)
                        && shells.path_of(id).is_some_and(|p| probed_paths.contains(p))
                })
                .map(|(id, _)| id.clone())
                .collect();
            for pane_id in wake {
                rendered_view::inbox::reported(self, &pane_id);
                terminal_inbox::reason_changed(self, &pane_id);
            }
        }
        Ok(())
    }

    /// Persists the harness of a pane without emitting message reasons yet. The state a harness
    /// reported goes with it, so that no status is shown without its harness.
    fn save_terminal_harness(
        &mut self,
        id: &str,
        harness: Option<TerminalHarness>,
    ) -> Result<bool> {
        let mut saved = self.pane(id)?.stored.clone();
        if saved.pane.terminal_harness == harness {
            return Ok(false);
        }
        if harness.is_none() {
            terminal_status::clear_reported(&mut saved);
        }
        saved.pane.terminal_harness = harness;
        self.save_pane(id, saved, "terminal-harness", Vec::new())?;
        Ok(true)
    }

    /// Records the harness of a pane, and tells the apps when it changed.
    fn set_terminal_harness(&mut self, id: &str, harness: Option<TerminalHarness>) -> Result<()> {
        if self.save_terminal_harness(id, harness)? {
            terminal_inbox::reason_changed(self, id);
        }
        Ok(())
    }

    /// A scan of every terminal pane, or `None` when there is nothing to ask or the question
    /// cannot be put (no supervisor, an old one): the caller answers with what it knows. A failure
    /// is logged, once per change of kind.
    fn scan_of_every_terminal(&mut self) -> Option<Scan> {
        let made = self.select_targets(None).and_then(|(targets, capped)| {
            if targets.is_empty() {
                Ok(None)
            } else {
                self.start_scan(targets, !capped)
            }
        });
        match made {
            Ok(scan) => scan,
            Err(error) => {
                self.settle_supervisor_call(SCAN_FAILED, Err(error));
                None
            }
        }
    }

    /// `agent.list`: the agent panes and the terminal panes that run a known harness (see
    /// `peer_listing`), as fresh as `after_foreground` makes them.
    pub(crate) fn agent_list(&mut self, sender: Pane) -> Result<Outcome> {
        let listed =
            self.after_foreground(move |core| core.peer_listing(&sender).map(Outcome::Reply))?;
        Ok(match listed {
            Outcome::Offload(offload) => Outcome::Offload(offload.concurrent()),
            answered => answered,
        })
    }

    /// Answers a request with `answer`, which reads what the terminals run. They are as fresh as
    /// [`FRESH_MS`], by a scan the reply waits for. A terminal never makes the request fail: with
    /// no supervisor, an old one or a scan that fails, it is answered from what is known.
    pub(crate) fn after_foreground(
        &mut self,
        answer: impl FnOnce(&mut Core) -> Result<Outcome> + Send + 'static,
    ) -> Result<Outcome> {
        let now = self.now_ms();
        let fresh = self
            .foreground()
            .scanned
            .is_some_and(|at| within_ms(now, at, FRESH_MS))
            && shell::all_asked(self);
        let scan = if fresh {
            None
        } else {
            self.scan_of_every_terminal()
        };
        let Some(mut scan) = scan else {
            return answer(self);
        };
        scan.shells_to_probe = shell::unprobed_live(self);
        let used = scan.supervisor.clone();
        let ids: Vec<String> = scan
            .targets
            .iter()
            .map(|target| target.pane_id.clone())
            .collect();
        Ok(Outcome::Offload(Offload::new(
            "Terminal scan timed out",
            SCAN_TIMEOUT,
            move || scan.run(),
            move |core, scanned| {
                let applied = core.finish_foreground(&used, scanned, &ids);
                core.settle_supervisor_call(SCAN_FAILED, applied);
                answer(core)
            },
        )))
    }
}

#[cfg(test)]
pub(crate) mod tests;
