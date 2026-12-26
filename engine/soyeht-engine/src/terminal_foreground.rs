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

use crate::{
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
    offload::Offload,
    supervisor_handle::Supervisor,
    terminal_status,
    tick_due::Next,
};
use package::{Packaged, Process, Versions};
pub(crate) use shared_server::{SharedBy, shared_server, without_shared_server};
use soyeht_protocol::{Pane, PaneMode, PaneState, TerminalHarness};
use soyeht_ptyd::wire::{MAX_FOREGROUND, Program, Request, Response};
use std::{cell::OnceCell, collections::BTreeSet, time::Duration};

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
    /// When the next coalesced scan may start, in the engine's clock.
    next_ms: i64,
    /// When the last scan that left no pane that printed unread was applied.
    scanned_ms: Option<i64>,
    /// The terminal panes that printed since they were last read.
    printed: BTreeSet<String>,
    /// The versions that manifests said, by process.
    versions: Versions,
}

impl Service {
    /// Notes that pane `id` printed, so its foreground may have changed.
    pub(crate) fn note_output(&mut self, id: &str) {
        self.printed.insert(id.to_owned());
    }

    /// Pane `id` was closed.
    pub(crate) fn forget(&mut self, id: &str) {
        self.versions.forget(id);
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
    /// Whether it leaves no pane that printed unread, so that every harness is known after it.
    whole: bool,
    supervisor: Supervisor,
    targets: Vec<Target>,
}

/// The process of a known harness that has the foreground of a terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Front {
    pub(crate) pid: u32,
    /// The name the harness gives itself when it reports its state, if it was seen to.
    pub(crate) reports_as: Option<&'static str>,
    /// Whether it reports only when the terminal answers its question first (ADR 0211).
    pub(crate) asks_first: bool,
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
    whole: bool,
    found: Vec<Found>,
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
    /// Asks the supervisor and matches the programs it reports. It runs with no lock. A pane the
    /// supervisor does not answer for keeps what it had: the supervisor could not read it, which
    /// does not say the harness left. It waits for the supervisor alone: a version that only a
    /// manifest says is read by a job of its own, once the scan is applied ([`package`]).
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
        let found = self
            .targets
            .iter()
            .filter_map(|target| {
                let answer = answers
                    .iter()
                    .find(|answer| answer.instance_id == target.instance_id)?;
                let (harness, packaged) = harness_of(&answer.programs, &on_path).unzip();
                // Programs were left out for want of room (a large build in another pane used the
                // budget): none shown does not say none runs, so the pane keeps what it had.
                if answer.truncated && harness.is_none() {
                    return None;
                }
                Some(Found {
                    pane_id: target.pane_id.clone(),
                    instance_id: target.instance_id.clone(),
                    harness,
                    packaged: packaged.flatten(),
                })
            })
            .collect();
        Ok(Scanned {
            number: self.number,
            whole: self.whole,
            found,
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
    };
    let packaged = harness.version.is_none().then(|| matched.packaged());
    Some(((harness, front), packaged.flatten()))
}

impl Core {
    /// The terminal panes a scan asks the supervisor about (only those in `only`, when given), and
    /// the panes that keep a harness after their process ended, which are cleared with no
    /// question. A sign-in terminal runs a program Soyeht started for its agent, never a harness
    /// the person chose, so it is not asked about.
    pub(crate) fn foreground_targets(
        &mut self,
        only: Option<&BTreeSet<String>>,
    ) -> Result<Vec<Target>> {
        let mut targets = Vec::new();
        let mut gone = Vec::new();
        for (id, running) in &self.panes {
            let stored = &running.stored;
            if stored.closed
                || stored.pane.mode != PaneMode::Terminal
                || self.agents.has(id)
                || self.agents.is_login_terminal(id)
            {
                continue;
            }
            match &stored.instance_id {
                Some(instance_id) if stored.pane.state != PaneState::Dead => {
                    if only.is_none_or(|only| only.contains(id)) && targets.len() < MAX_FOREGROUND {
                        targets.push(Target {
                            pane_id: id.clone(),
                            instance_id: instance_id.clone(),
                        });
                    }
                }
                _ if stored.pane.terminal_harness.is_some() => gone.push(id.clone()),
                _ => {}
            }
        }
        // A process that ended, or a pane restored with the harness of its last run, is a plain
        // terminal until a scan says otherwise.
        for id in gone {
            self.set_terminal_harness(&id, None)?;
        }
        Ok(targets)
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
        let printed = &mut self.foreground_mut().printed;
        for target in &targets {
            printed.remove(&target.pane_id);
        }
        Ok(Some(Scan {
            number: self.terminal_status_mut().number_read(),
            whole,
            supervisor,
            targets,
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
        if now < self.foreground().next_ms || self.background.is_active(SCAN_JOB) {
            return Ok(());
        }
        let printed: BTreeSet<String> = self.panes_to_read().cloned().collect();
        if printed.is_empty() {
            return Ok(());
        }
        self.foreground_mut().next_ms = now + INTERVAL_MS;
        let whole = printed == self.foreground().printed;
        let targets = self.foreground_targets(Some(&printed))?;
        // A mark of a pane that cannot be read (closed, ended, a sign-in terminal) is dropped; the
        // marks of the panes to read stay until their scan starts, so a scan that cannot start
        // (no supervisor, an old one) or fails leaves them for the next.
        let readable: BTreeSet<String> = targets
            .iter()
            .map(|target| target.pane_id.clone())
            .collect();
        self.foreground_mut()
            .printed
            .retain(|id| readable.contains(id) || !printed.contains(id));
        if targets.is_empty() {
            return Ok(());
        }
        let ids: Vec<String> = targets
            .iter()
            .map(|target| target.pane_id.clone())
            .collect();
        let Some(scan) = self.start_scan(targets, whole)? else {
            // A supervisor that cannot be asked will not be asked: nothing is kept for it.
            self.foreground_mut().printed.clear();
            return Ok(());
        };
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
            next.at_ms(now, self.foreground().next_ms);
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
            whole,
            found,
        } = match self.settle_if_current(used, scanned) {
            Ok(Some(scanned)) => scanned,
            other => {
                self.remark(ids);
                return other.map(|_| ());
            }
        };
        if whole {
            self.foreground_mut().scanned_ms = Some(self.now_ms());
        }
        for Found {
            pane_id,
            instance_id,
            harness,
            packaged,
        } in found
        {
            let current = self.panes.get(&pane_id).is_some_and(|running| {
                !running.stored.closed
                    && running.stored.instance_id.as_deref() == Some(instance_id.as_str())
            });
            if !current {
                continue;
            }
            let (harness, front) = harness.unzip();
            // The answer of a scan that a later one overtook is out of date.
            if terminal_status::take_front(self, &pane_id, &instance_id, number, front)? {
                let packaged = packaged.map(|packaged| Process::new(&instance_id, packaged));
                let known = self.foreground_mut().versions.seen(&pane_id, packaged);
                let harness = harness.map(|harness| TerminalHarness {
                    version: harness.version.or(known),
                    ..harness
                });
                self.set_terminal_harness(&pane_id, harness)?;
                package::read_version(self, &pane_id);
            }
        }
        Ok(())
    }

    /// Records the harness of a pane, and tells the apps when it changed.
    fn set_terminal_harness(&mut self, id: &str, harness: Option<TerminalHarness>) -> Result<()> {
        let mut saved = self.pane(id)?.stored.clone();
        if saved.pane.terminal_harness == harness {
            return Ok(());
        }
        saved.pane.terminal_harness = harness;
        self.save_pane(id, saved, "terminal-harness", Vec::new())
    }

    /// A scan of every terminal pane, or `None` when there is nothing to ask or the question
    /// cannot be put (no supervisor, an old one): the caller answers with what it knows. A failure
    /// is logged, once per change of kind.
    fn scan_of_every_terminal(&mut self) -> Option<Scan> {
        let made = self.foreground_targets(None).and_then(|targets| {
            if targets.is_empty() {
                Ok(None)
            } else {
                self.start_scan(targets, true)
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
        let fresh = self
            .foreground()
            .scanned_ms
            .is_some_and(|at| self.now_ms().saturating_sub(at) < FRESH_MS);
        let scan = if fresh {
            None
        } else {
            self.scan_of_every_terminal()
        };
        let Some(scan) = scan else {
            return answer(self);
        };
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
