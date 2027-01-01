//! The state a harness in a terminal pane reports of itself (contract 05, section 3.1).
//!
//! Some harness programs write their state into the terminal's output. The job that reads a pane's
//! output finds those reports with no lock ([`scan`]), and what they come to is taken in under the
//! lock, at most one report for each id. The bytes go on to the clients unchanged.
//!
//! **A report is a hint, never permission.** Any program of the pane, a file it shows or a remote
//! machine can print one. It changes what the pane shows and nothing else.
//!
//! **Whose report it is.** A report counts only while the harness it names is the foreground
//! program, and it is tied to that process. The engine learns the foreground by reading it
//! (`terminal_foreground`), so a report arrives before the read that proves whose it is. It is
//! therefore kept until a read that started after it ([`Tracker::waiting`]), and shown at once when
//! the process of the last read already matches. The read then lets it stand, gives it to the new
//! process, or drops it.
//!
//! **What ends a report** is that process leaving the foreground, not a clock: a program that is
//! killed or suspended says nothing. So a pane that holds a report is read again whenever it
//! prints, also with no app watching ([`Service::needs_read`]).
//!
//! What was reported is kept in memory. Output the engine only catches up on, printed while it was
//! away, is not news, so a report in it is not taken: a harness that has been at a dialog since
//! before a restart is unknown until it reports again.

mod answer;
mod reports;
mod scan;

use crate::{
    core::Core,
    errors::{self, Result},
    model::StoredPane,
    ports::Clock,
    terminal_foreground::Front,
    tick_due::{Next, within_ms},
};
use answer::Question;
pub(crate) use reports::LiveReport;
use reports::{News, Report, Reports, Shown, State};
use soyeht_protocol::{Pane, PaneMode, PaneState, StateSource};
use soyeht_ptyd::wire::Output;
use std::{collections::BTreeMap, sync::Arc};

/// The phrase of a terminal pane nothing is known of.
pub(crate) const SHELL_ACTIVE: &str = "Shell active";
/// The shortest time between two changes of a pane that the clients are told: a program that
/// prints reports without end costs one change a second.
const PACE_MS: i64 = 1_000;

/// The output of a pane the engine catches up on: printed before it found the process (again).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CatchUp {
    /// The engine has been there all along.
    None,
    /// It has not read yet: all the supervisor holds at the first read is old.
    Everything,
    /// The output before this sequence of the process is old.
    Before(u64),
}

/// Snapshot of the live report for the harness currently in front of a pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Reported {
    pub(crate) pid: u32,
    pub(crate) through_shell: bool,
    pub(crate) state: LiveReport,
    /// Monotonic counter of the deciding report.
    pub(crate) at: u64,
}

/// What is held of one pane.
struct Tracker {
    /// The process the output is of. Another one starts anew.
    instance_id: String,
    /// Tells this tracker from an earlier one of the same process: a read that started before the
    /// engine found the process again finds nothing that counts.
    made: u64,
    scanner: scan::Scanner,
    catch_up: CatchUp,
    /// The harness in front at the last read, when it was one.
    front: Option<Front>,
    /// The number of that read. An answer to an older one says nothing any more.
    read: u64,
    /// The reports of the process in front.
    live: Reports,
    /// The reports that arrived since the last read started, whose program no read proves yet.
    waiting: Reports,
    /// When the program in front first told its root since that read. A run tells its root first,
    /// so when the read finds another run, a part told before this is not of it.
    root_told: Option<u64>,
    questions: answer::Questions,
    /// When the clients were last told a change, and whether they are owed one.
    told_ms: Option<i64>,
    owed: bool,
    /// Counts live reports other than `idle`/`done` and foreground changes (contract 29, H3).
    non_idle_changes: u64,
    /// Whether non-passive input reached the pane since the newest `idle`/`done` report (H5).
    input_since_idle: bool,
}

impl Tracker {
    fn new(instance_id: &str, made: u64) -> Self {
        Self {
            instance_id: instance_id.to_owned(),
            made,
            scanner: scan::Scanner::default(),
            catch_up: CatchUp::None,
            front: None,
            read: 0,
            live: Reports::default(),
            waiting: Reports::default(),
            root_told: None,
            questions: answer::Questions::default(),
            told_ms: None,
            owed: false,
            non_idle_changes: 0,
            input_since_idle: false,
        }
    }

    fn note_live_report(&mut self, report: &Report) {
        if matches!(report.state, State::Idle | State::Done) {
            if report.id.is_empty() {
                self.input_since_idle = false;
            }
        } else {
            self.non_idle_changes = self.non_idle_changes.wrapping_add(1);
        }
    }

    /// Whether the process in front is the program `report` is from. A `clear` names none.
    fn is_from_front(&self, report: &Report) -> bool {
        let in_front = self.front.as_ref().and_then(|front| front.reports_as);
        report.state == State::Clear || (in_front.is_some() && in_front == report.app.as_deref())
    }

    /// Takes in a report that just arrived.
    fn arrived(&mut self, mut report: Report) {
        if report.app.is_none() {
            let above = self.waiting.app_above(&report.id);
            report.app = above
                .or_else(|| self.live.app_above(&report.id))
                .map(str::to_owned);
        }
        let known = report
            .app
            .as_deref()
            .is_some_and(crate::terminal_foreground::is_a_reporter);
        if report.state != State::Clear && !known {
            return;
        }
        if self.is_from_front(&report) {
            self.note_live_report(&report);
            self.live.hold(report.clone());
            if report.id.is_empty() && report.state != State::Clear {
                self.root_told.get_or_insert(report.at);
            }
        }
        self.waiting.tell(report);
    }

    /// Takes in what the read numbered `read` found in front.
    fn read_front(&mut self, read: u64, front: Option<Front>) {
        if self.front != front {
            let program = |front: &Option<Front>| front.as_ref().and_then(|front| front.reports_as);
            let again = program(&self.front).is_some() && program(&self.front) == program(&front);
            let root = self.root_told.filter(|_| again);
            self.front = front;
            self.live.clear();
            self.non_idle_changes = self.non_idle_changes.wrapping_add(1);
            self.input_since_idle = false;
            for report in self.waiting.clone().iter() {
                let is_of_before = !report.id.is_empty() && root.is_some_and(|at| report.at < at);
                if self.is_from_front(report) && !is_of_before {
                    self.note_live_report(report);
                    self.live.hold(report.clone());
                }
            }
        }
        self.read = read;
        self.waiting.forget_before(read);
        self.root_told = self.root_told.filter(|at| *at > read);
    }
}

/// The reports of every terminal pane.
#[derive(Default)]
pub(crate) struct Service {
    trackers: BTreeMap<String, Tracker>,
    /// Counts the reports that arrive and the reads of the foreground that start, in one order
    /// (and the trackers, which only have to differ).
    count: u64,
}

impl Service {
    fn tracker(&mut self, pane_id: &str, instance_id: &str) -> &mut Tracker {
        let made = self.next();
        let tracker = self
            .trackers
            .entry(pane_id.to_owned())
            .or_insert_with(|| Tracker::new(instance_id, made));
        if tracker.instance_id != instance_id {
            *tracker = Tracker::new(instance_id, made);
        }
        tracker
    }

    fn next(&mut self) -> u64 {
        self.count += 1;
        self.count
    }

    /// The number of a read of the foreground that starts now.
    pub(crate) fn number_read(&mut self) -> u64 {
        self.next()
    }

    /// Whether the pane has to be read when it prints although no app watches: it holds a report
    /// that only the foreground can end, or one that waits for a read.
    pub(crate) fn needs_read(&self, pane_id: &str) -> bool {
        self.trackers
            .get(pane_id)
            .is_some_and(|tracker| !tracker.live.is_empty() || !tracker.waiting.is_empty())
    }

    /// The pane has a process now, or has it again: what was held is of before.
    pub(crate) fn adopted(&mut self, pane_id: &str, instance_id: &str) {
        let mut tracker = Tracker::new(instance_id, self.next());
        if let Some(before) = self.trackers.remove(pane_id)
            && before.instance_id == instance_id
        {
            tracker.questions = before.questions.after_a_lost_link();
        }
        self.trackers.insert(pane_id.to_owned(), tracker);
    }

    /// The process ran while the engine was away from it (a restart, a lost link).
    pub(crate) fn found_again(&mut self, pane_id: &str) {
        if let Some(tracker) = self.trackers.get_mut(pane_id) {
            tracker.catch_up = CatchUp::Everything;
        }
    }

    pub(crate) fn forget(&mut self, pane_id: &str) {
        self.trackers.remove(pane_id);
    }

    /// What the job that reads the pane's output takes along to find the reports in it.
    pub(crate) fn search(
        &mut self,
        pane_id: &str,
        instance_id: &str,
        clock: Arc<dyn Clock>,
    ) -> Search {
        let tracker = self.tracker(pane_id, instance_id);
        Search {
            made: tracker.made,
            clock,
            scanner: tracker.scanner.clone(),
            catch_up: tracker.catch_up,
        }
    }
}

/// The search for reports, on its way through the output of a pane: it runs with no lock, and what
/// it found is taken in when the output is.
pub(crate) struct Search {
    made: u64,
    clock: Arc<dyn Clock>,
    scanner: scan::Scanner,
    catch_up: CatchUp,
}

/// What a search found in one read, and where the next one goes on.
pub(crate) struct Found {
    made: u64,
    scanner: scan::Scanner,
    catch_up: CatchUp,
    news: News,
    question: Option<Question>,
}

impl Search {
    /// Searches `bytes`, the output of a read that asked from `asked_seq`.
    pub(crate) fn run(mut self, output: &Output, bytes: &[u8], asked_seq: u64) -> Found {
        if output.from_seq != asked_seq {
            // The supervisor dropped the output in between, and with it the rest of a sequence.
            self.scanner = scan::Scanner::default();
        }
        let old_until = match self.catch_up {
            CatchUp::None => 0,
            CatchUp::Everything => output.end_seq,
            CatchUp::Before(seq) => seq,
        };
        let mut news = News::default();
        let mut question = None;
        let read_ms = self.clock.now_ms();
        self.scanner.feed(bytes, |body, end| {
            if output.from_seq.saturating_add(end as u64) <= old_until {
                return;
            }
            if body == b"?" {
                let by_bell = bytes.get(end - 1) == Some(&scan::BEL);
                question = Some(Question { by_bell, read_ms });
            } else if let Some(report) = scan::report(body) {
                news.tell(report);
            }
        });
        Found {
            made: self.made,
            scanner: self.scanner,
            catch_up: if output.next_seq < old_until {
                CatchUp::Before(old_until)
            } else {
                CatchUp::None
            },
            news,
            question,
        }
    }
}

/// Whether the state of the pane is one this module gives or takes back: a process that is
/// starting, being restored or gone says more than a report.
fn is_open(stored: &StoredPane) -> bool {
    !stored.closed
        && stored.pane.mode == PaneMode::Terminal
        && stored.instance_id.is_some()
        && matches!(
            stored.pane.state,
            PaneState::Unknown | PaneState::Working | PaneState::Idle | PaneState::WaitingForYou
        )
}

/// A terminal whose process is gone or being replaced has no harness to know anything of.
pub(crate) fn end_with_the_process(pane: &mut Pane) {
    if pane.mode == PaneMode::Terminal
        && matches!(pane.state, PaneState::Dead | PaneState::Recovering)
    {
        pane.source = StateSource::None;
        pane.confidence = 0.0;
        pane.terminal_harness = None;
    }
}

/// What a pane shows when the engine has its process (again). The question a hook told of the same
/// process (`asked`) outlives a lost link; the reports do not.
pub(crate) fn show_adopted(pane: &mut Pane, asked: bool) {
    let shown = if pane.exit_code.is_some() {
        Shown::exited()
    } else if asked {
        Shown::asked()
    } else {
        Shown::nothing()
    };
    show(pane, shown);
}

fn show(pane: &mut Pane, shown: Shown) {
    pane.state = shown.state;
    pane.source = shown.source;
    pane.confidence = shown.confidence;
    pane.phrase = shown.phrase.into();
}

/// Reports live in memory only: an open terminal restored with an OSC state shows nothing until
/// the harness reports again (contract 05, section 3.1). So does one whose harness ended.
pub(crate) fn clear_reported(stored: &mut StoredPane) -> bool {
    if stored.closed
        || stored.pane.mode != PaneMode::Terminal
        || stored.pane.source != StateSource::Osc
        || !matches!(
            stored.pane.state,
            PaneState::Unknown | PaneState::Working | PaneState::Idle | PaneState::WaitingForYou
        )
    {
        return false;
    }
    show(&mut stored.pane, Shown::nothing());
    true
}

/// Takes in what the search of a read found, when the output of the read was.
pub(crate) fn take_reports(
    core: &mut Core,
    id: &str,
    instance_id: &str,
    found: Found,
) -> Result<()> {
    let service = core.terminal_status_mut();
    // What arrives now came after every read of the foreground that has started.
    let at = service.count + 1;
    service.count += found.news.len() as u64;
    let tracker = service.tracker(id, instance_id);
    if tracker.made != found.made {
        return Ok(());
    }
    tracker.scanner = found.scanner;
    tracker.catch_up = found.catch_up;
    if let Some(question) = found.question {
        answer::arrived(core, id, question);
    }
    let news = found.news.into_reports();
    if news.is_empty() {
        return Ok(());
    }
    let steps = news.len();
    for (step, (report, at)) in news.into_iter().zip(at..).enumerate() {
        let tracker = core.terminal_status_mut().tracker(id, instance_id);
        tracker.arrived(Report { at, ..report });
        // A turn that ends in the same read had started, and took a message.
        if step + 1 < steps {
            crate::rendered_view::inbox::passed(core, id);
        }
    }
    show_status(core, id)?;
    crate::rendered_view::inbox::reported(core, id);
    Ok(())
}

/// Whether the read of the foreground numbered `read` is still current for `id`.
pub(crate) fn is_current_read(core: &Core, id: &str, instance_id: &str, read: u64) -> bool {
    core.terminal_status()
        .trackers
        .get(id)
        .filter(|tracker| tracker.instance_id == instance_id)
        .is_none_or(|tracker| read >= tracker.read)
}

/// Takes in what the read of the foreground numbered `read` found in the pane. `false` when a
/// read that started later was taken in before: this one is out of date.
pub(crate) fn take_front(
    core: &mut Core,
    id: &str,
    instance_id: &str,
    read: u64,
    front: Option<Front>,
) -> Result<bool> {
    let tracker = core.terminal_status_mut().tracker(id, instance_id);
    if read < tracker.read {
        return Ok(false);
    }
    tracker.read_front(read, front);
    show_status(core, id)?;
    Ok(true)
}

/// The live report of the harness currently in front of `pane_id`, if any.
pub(crate) fn live_report(core: &Core, pane_id: &str) -> Option<Reported> {
    let stored = &core.panes.get(pane_id)?.stored;
    if !is_open(stored) {
        return None;
    }
    let instance_id = stored.instance_id.as_deref()?;
    let tracker = core
        .terminal_status()
        .trackers
        .get(pane_id)
        .filter(|tracker| tracker.instance_id == instance_id)?;
    let front = tracker.front?;
    let (state, at) = tracker.live.live_state()?;
    Some(Reported {
        pid: front.pid,
        through_shell: front.through_shell,
        state,
        at,
    })
}

/// Monotonic count of non-idle reports and foreground changes for `pane_id`.
pub(crate) fn non_idle_changes(core: &Core, pane_id: &str) -> u64 {
    core.terminal_status()
        .trackers
        .get(pane_id)
        .map_or(0, |tracker| tracker.non_idle_changes)
}

/// Current monotonic counter of reports and foreground reads.
pub(crate) fn current_count(core: &Core) -> u64 {
    core.terminal_status().count
}

/// Whether non-passive input reached `pane_id` since its newest `idle`/`done` report.
pub(crate) fn input_since_report(core: &Core, pane_id: &str) -> bool {
    core.terminal_status()
        .trackers
        .get(pane_id)
        .is_some_and(|tracker| tracker.input_since_idle)
}

/// Notes that non-passive input reached `pane_id`.
/// Says whether it is the first one since.
pub(crate) fn note_input(core: &mut Core, pane_id: &str) -> bool {
    let tracker = core.terminal_status_mut().trackers.get_mut(pane_id);
    tracker.is_some_and(|tracker| !std::mem::replace(&mut tracker.input_since_idle, true))
}

/// Makes the pane show what is known of its harness now: the question a hook told, else what
/// the reports say, else nothing. The first change is told at once and the later ones at most
/// once every [`PACE_MS`], the newest winning.
fn show_status(core: &mut Core, id: &str) -> Result<()> {
    let open = core.panes.get(id).map(|running| &running.stored);
    let Some(mut saved) = open.filter(|stored| is_open(stored)).cloned() else {
        return Ok(());
    };
    let instance_id = errors::invariant(
        saved.instance_id.clone(),
        "A terminal with a state of its harness has no process",
    )?;
    let asked = core.rendered_views().holds_question(id);
    let now = core.now_ms();
    let tracker = core.terminal_status_mut().tracker(id, &instance_id);
    let known = if asked {
        Some(Shown::asked())
    } else {
        tracker.live.shown()
    };
    let pane = &mut saved.pane;
    let ours = matches!(pane.source, StateSource::Osc | StateSource::Hook);
    let Some(shown) = known.or_else(|| ours.then(Shown::nothing)) else {
        tracker.owed = false;
        return Ok(());
    };
    let same = pane.state == shown.state
        && pane.source == shown.source
        && pane.confidence == shown.confidence
        && pane.phrase == shown.phrase;
    // A clock that was set back does not hold a change for longer than the pace.
    let paced = |told: i64| within_ms(now, told, PACE_MS);
    tracker.owed = !same && tracker.told_ms.is_some_and(paced);
    if same || tracker.owed {
        return Ok(());
    }
    tracker.told_ms = Some(now);
    show(pane, shown);
    core.save_runtime(id, saved)?;
    // Paced with what the pane shows, however often the program reports.
    crate::terminal_inbox::reason_changed(core, id);
    Ok(())
}

/// The tick's part: looks at the questions and tells the changes that waited for their turn.
pub(crate) fn advance(core: &mut Core) -> Result<()> {
    answer::advance(core);
    let mut owed = Vec::new();
    for (id, tracker) in &mut core.terminal_status_mut().trackers {
        // Taken now, and set again when its turn has not come: a pane that ended meanwhile is
        // owed nothing.
        if std::mem::take(&mut tracker.owed) {
            owed.push(id.clone());
        }
    }
    for id in owed {
        show_status(core, &id)?;
    }
    Ok(())
}

/// When the tick must run for a question or a change that waits.
pub(crate) fn due(core: &Core, next: &mut Next, now: i64) {
    answer::due(core, next, now);
    for tracker in core.terminal_status().trackers.values() {
        if let (true, Some(told)) = (tracker.owed, tracker.told_ms) {
            next.after_ms(now, Some(told), PACE_MS);
        }
    }
}

/// Shows again what is known of the pane after the question a hook told changed: a failure of it
/// must not fail the hook, whose question is already held or over.
pub(crate) fn question_changed(core: &mut Core, id: &str) {
    errors::log_if_failed("engine.terminal_status_failed", show_status(core, id));
}

#[cfg(test)]
pub(crate) mod tests;
