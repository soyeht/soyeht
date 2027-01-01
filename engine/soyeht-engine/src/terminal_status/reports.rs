//! The reports of a harness: which ones are held, and the state of the pane they give
//! (contract 05, section 3.1).

use soyeht_protocol::{PaneState, StateSource, limits::STATUS_REPORTS};

/// What a harness waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Permission,
    Question,
    Auth,
}

impl Kind {
    pub(super) fn told(value: &str) -> Option<Self> {
        match value {
            "permission" => Some(Self::Permission),
            "question" => Some(Self::Question),
            "auth" => Some(Self::Auth),
            _ => None,
        }
    }
}

/// The state a harness's live reports currently give, for typing into a hand-started harness
/// (contract 29, H2–H5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LiveReport {
    Idle,
    Blocked,
    Working,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum State {
    Working,
    Blocked(Option<Kind>),
    Idle,
    Done,
    Error,
    /// Not a state: it takes away the report of its id and those below it.
    Clear,
}

/// One report, as it was told.
#[derive(Debug, Clone)]
pub(super) struct Report {
    /// The part of the program it is about, `/` between a part and one below it; empty for the
    /// program itself (the root).
    pub(super) id: String,
    /// The program it says it is from, its own or the one of the nearest part above it.
    pub(super) app: Option<String>,
    pub(super) state: State,
    /// When it arrived, in the count that also numbers the reads of the foreground.
    pub(super) at: u64,
}

/// Whether `id` is `top` or a part below it. Everything is below the root.
fn is_within(id: &str, top: &str) -> bool {
    top.is_empty()
        || id
            .strip_prefix(top)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// What one read of the output told, in order: a turn that starts and ends in it is still told as
/// one. Without room, a report that a later one of the same part replaces goes first.
#[derive(Default)]
pub(super) struct News(Vec<Report>);

impl News {
    pub(super) fn tell(&mut self, mut report: Report) {
        if report.app.is_none() {
            report.app = app_above(&self.0, &report.id).map(str::to_owned);
        }
        let again = |last: &Report| {
            (&last.id, &last.app, last.state) == (&report.id, &report.app, report.state)
        };
        if self.0.last().is_some_and(again) {
            return;
        }
        if self.0.len() >= STATUS_REPORTS {
            let replaced = (0..self.0.len()).find(|&at| {
                let (held, later) = (&self.0[at], &self.0[at + 1..]);
                held.state != State::Clear && later.iter().any(|other| other.id == held.id)
            });
            self.0
                .remove(replaced.unwrap_or_else(|| least_needed(&self.0)));
        }
        self.0.push(report);
    }

    pub(super) fn len(&self) -> usize {
        self.0.len()
    }

    pub(super) fn into_reports(self) -> Vec<Report> {
        self.0
    }
}

/// The report of a full list that goes: the oldest of a part that neither waits for the person nor
/// ends one, else of any part, and the root only when there is nothing else.
fn least_needed(held: &[Report]) -> usize {
    let is_part = |report: &Report| !report.id.is_empty();
    let is_needed = |report: &Report| matches!(report.state, State::Blocked(_) | State::Clear);
    held.iter()
        .position(|report| is_part(report) && !is_needed(report))
        .or_else(|| held.iter().position(is_part))
        .unwrap_or(0)
}

/// The program told in `held` by the nearest part above `id`.
fn app_above<'held>(held: &'held [Report], id: &str) -> Option<&'held str> {
    let mut below = id;
    while !below.is_empty() {
        let above = below.rsplit_once('/').map_or("", |(above, _)| above);
        // Search newest-first so an earlier `clear` with `app: None` does not hide a newer one.
        let ended = |held: &Report| held.state == State::Clear && is_within(above, &held.id);
        let told = held
            .iter()
            .rev()
            .find(|held| held.id == above || ended(held));
        if let Some(app) = told.and_then(|held| held.app.as_deref()) {
            return Some(app);
        }
        below = above;
    }
    None
}

/// The newest report of each id, the least recently changed first.
#[derive(Clone, Default)]
pub(super) struct Reports(Vec<Report>);

impl Reports {
    /// Takes `report` in as news to be passed on: a `clear` stays among them, since it also ends
    /// what whoever they are passed to holds. A report with no program takes the one of the
    /// nearest part above it.
    pub(super) fn tell(&mut self, mut report: Report) {
        if report.app.is_none() {
            report.app = self.app_above(&report.id).map(str::to_owned);
        }
        if report.state == State::Clear {
            self.0.retain(|held| !is_within(&held.id, &report.id));
        } else {
            self.0
                .retain(|held| held.id != report.id || held.state == State::Clear);
        }
        self.push(report);
    }

    /// Takes `report` in as what now holds: a `clear` ends reports and is not one.
    pub(super) fn hold(&mut self, report: Report) {
        if report.state == State::Clear {
            self.0.retain(|held| !is_within(&held.id, &report.id));
        } else {
            self.0.retain(|held| held.id != report.id);
            self.push(report);
        }
    }

    fn push(&mut self, report: Report) {
        if self.0.len() >= STATUS_REPORTS {
            self.0.remove(least_needed(&self.0));
        }
        self.0.push(report);
    }

    /// The program told by the nearest part above `id`.
    pub(super) fn app_above(&self, id: &str) -> Option<&str> {
        app_above(&self.0, id)
    }

    /// Forgets what arrived before the read of the foreground numbered `read` started.
    pub(super) fn forget_before(&mut self, read: u64) {
        self.0.retain(|report| report.at > read);
    }

    pub(super) fn clear(&mut self) {
        self.0.clear();
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = &Report> {
        self.0.iter()
    }

    /// What the live reports say the harness does, and the sequence number of the deciding report.
    pub(super) fn live_state(&self) -> Option<(LiveReport, u64)> {
        if let Some(at) = self
            .0
            .iter()
            .filter(|report| matches!(report.state, State::Blocked(_)))
            .map(|report| report.at)
            .max()
        {
            return Some((LiveReport::Blocked, at));
        }
        let root = self.0.iter().find(|report| report.id.is_empty())?;
        let state = match root.state {
            State::Idle | State::Done => LiveReport::Idle,
            State::Working => LiveReport::Working,
            State::Error => LiveReport::Error,
            State::Blocked(_) | State::Clear => return None,
        };
        Some((state, root.at))
    }

    /// What the reports that hold say the pane does; `None` when they say nothing. A `blocked`
    /// counts whatever part tells it: a program reports a screen of its start under an id of its
    /// own while its root still says `idle`.
    pub(super) fn shown(&self) -> Option<Shown> {
        let blocked = self.0.iter().filter_map(|report| match report.state {
            State::Blocked(kind) => Some(kind),
            _ => None,
        });
        // The newest of the ones that say what they wait for, else one that does not say.
        if let Some(kind) = blocked.reduce(|held, newer| newer.or(held)) {
            return Some(Shown::waiting(kind));
        }
        let root = self.0.iter().find(|report| report.id.is_empty())?;
        Some(match root.state {
            State::Working => Shown::told(PaneState::Working, SURE, "Working"),
            State::Idle | State::Done => Shown::told(PaneState::Idle, SURE, "Waits at its prompt"),
            State::Error => Shown::told(PaneState::Idle, LESS_SURE, "Stopped with an error"),
            State::Blocked(_) | State::Clear => return None,
        })
    }
}

/// The two confidences of a report. They are chosen, not measured: a report is a hint, so below 1.
const SURE: f64 = 0.9;
const LESS_SURE: f64 = 0.7;

const ASKS_PERMISSION: &str = "Asks for permission";

/// What a terminal pane shows of its harness. The phrase is the engine's own, never the report's.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Shown {
    pub(super) state: PaneState,
    pub(super) source: StateSource,
    pub(super) confidence: f64,
    pub(super) phrase: &'static str,
}

impl Shown {
    fn told(state: PaneState, confidence: f64, phrase: &'static str) -> Self {
        Self {
            state,
            source: StateSource::Osc,
            confidence,
            phrase,
        }
    }

    fn waiting(kind: Option<Kind>) -> Self {
        let (confidence, phrase) = match kind {
            Some(Kind::Permission) => (SURE, ASKS_PERMISSION),
            Some(Kind::Question) => (SURE, "Asks a question"),
            Some(Kind::Auth) => (SURE, "Asks for a sign-in"),
            None => (LESS_SURE, "Waits for you"),
        };
        Self::told(PaneState::WaitingForYou, confidence, phrase)
    }

    /// The question a hook of the harness told (contract 28, section 7), which is about a tool the
    /// person is asked to allow.
    pub(super) fn asked() -> Self {
        Self {
            state: PaneState::WaitingForYou,
            source: StateSource::Hook,
            confidence: 1.0,
            phrase: ASKS_PERMISSION,
        }
    }

    /// A terminal whose process ended.
    pub(super) fn exited() -> Self {
        Self {
            state: PaneState::Dead,
            phrase: "Shell exited",
            ..Self::nothing()
        }
    }

    /// A terminal nothing is known of.
    pub(super) fn nothing() -> Self {
        Self {
            state: PaneState::Unknown,
            source: StateSource::None,
            confidence: 0.0,
            phrase: super::SHELL_ACTIVE,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{super::scan, *};

    fn told(body: &str) -> Report {
        scan::report(body.as_bytes()).unwrap()
    }

    fn holding(bodies: &[&str]) -> Reports {
        let mut reports = Reports::default();
        for body in bodies {
            reports.hold(told(body));
        }
        reports
    }

    #[test]
    fn the_live_reports_give_the_state_the_contract_lists_for_them() {
        use PaneState::{Idle, WaitingForYou, Working};
        for (bodies, state, confidence, phrase) in [
            (
                &["state=blocked:kind=permission"][..],
                WaitingForYou,
                0.9,
                "Asks for permission",
            ),
            (
                &["state=blocked:kind=question"],
                WaitingForYou,
                0.9,
                "Asks a question",
            ),
            (
                &["state=blocked:kind=auth"],
                WaitingForYou,
                0.9,
                "Asks for a sign-in",
            ),
            (&["state=blocked"], WaitingForYou, 0.7, "Waits for you"),
            (
                &["state=blocked:kind=novel"],
                WaitingForYou,
                0.7,
                "Waits for you",
            ),
            (&["state=working"], Working, 0.9, "Working"),
            (&["state=idle"], Idle, 0.9, "Waits at its prompt"),
            (&["state=done"], Idle, 0.9, "Waits at its prompt"),
            (&["state=error"], Idle, 0.7, "Stopped with an error"),
            // A part that waits counts whatever the root says, before it or after it.
            (
                &[
                    "state=idle",
                    "state=blocked:kind=permission:id=startup/hooks",
                ],
                WaitingForYou,
                0.9,
                "Asks for permission",
            ),
            (
                &[
                    "state=blocked:kind=question:id=a",
                    "state=blocked:id=b",
                    "state=working",
                ],
                WaitingForYou,
                0.9,
                "Asks a question",
            ),
            // A part that does not wait says nothing of the pane.
            (
                &["state=idle", "state=working:id=a"],
                Idle,
                0.9,
                "Waits at its prompt",
            ),
        ] {
            let shown = holding(bodies).shown().unwrap();
            assert_eq!(shown, Shown::told(state, confidence, phrase), "{bodies:?}");
            assert_eq!(shown.source, StateSource::Osc);
        }
        for bodies in [
            &[][..],
            &["state=working:id=a"],
            &["state=idle", "state=clear"],
        ] {
            assert_eq!(holding(bodies).shown(), None, "{bodies:?}");
        }
    }

    #[test]
    fn a_clear_ends_its_id_and_those_below_it_and_with_no_id_all() {
        let all = [
            "state=idle",
            "state=idle:id=a",
            "state=idle:id=a/b",
            "state=idle:id=ab",
        ];
        for (clear, left) in [
            ("state=clear:id=a", &["", "ab"][..]),
            ("state=clear:id=a/b", &["", "a", "ab"]),
            ("state=clear:id=c", &["", "a", "a/b", "ab"]),
            ("state=clear", &[]),
        ] {
            let mut reports = holding(&all);
            reports.hold(told(clear));
            let ids: Vec<&str> = reports.iter().map(|report| report.id.as_str()).collect();
            assert_eq!(ids, left, "{clear}");
        }
    }

    #[test]
    fn news_keep_the_clear_that_whoever_hears_them_needs() {
        let mut news = Reports::default();
        for body in [
            "state=blocked:id=a",
            "state=clear:id=a",
            "state=idle",
            "state=working",
        ] {
            news.tell(told(body));
        }
        let mut held = holding(&["state=blocked:id=a/b", "state=blocked:id=a"]);
        for report in news.iter() {
            held.hold(report.clone());
        }
        assert_eq!(news.0.len(), 2);
        assert_eq!(held.shown().unwrap().state, PaneState::Working);
    }

    #[test]
    fn a_read_keeps_each_step_of_a_turn_and_no_more_than_it_may() {
        let mut news = News::default();
        news.tell(told("state=idle:app=codex"));
        news.tell(told("state=blocked:id=startup"));
        for _ in 0..STATUS_REPORTS {
            for body in ["state=working", "state=working", "state=idle"] {
                news.tell(told(body));
            }
        }
        let held = news.into_reports();
        assert_eq!(held.len(), STATUS_REPORTS);
        // The report that named its program made room, and the name stays.
        assert_eq!(held[0].id, "startup");
        assert_eq!(held[0].app.as_deref(), Some("codex"));
        let last: Vec<State> = held[held.len() - 2..].iter().map(|r| r.state).collect();
        assert_eq!(last, [State::Working, State::Idle]);
    }

    #[test]
    fn a_part_with_no_program_takes_the_one_of_the_nearest_part_above_it() {
        let mut news = Reports::default();
        for body in [
            "state=idle:app=codex",
            "state=idle:id=a:app=other",
            "state=idle:id=a/b/c",
        ] {
            news.tell(told(body));
        }
        assert_eq!(news.0[2].app.as_deref(), Some("other"));
        news.tell(told("state=idle:id=b"));
        assert_eq!(news.0[3].app.as_deref(), Some("codex"));
        let mut news = News::default();
        for body in [
            "state=idle:id=a:app=other",
            "state=clear",
            "state=idle:app=codex",
            "state=blocked:id=a/b",
        ] {
            news.tell(told(body));
        }
        assert_eq!(
            news.0[3].app.as_deref(),
            Some("codex"),
            "what a clear ended"
        );
        assert_eq!(Reports::default().app_above("a/b"), None);
    }

    #[test]
    fn app_above_finds_the_newest_report_past_an_earlier_clear() {
        let mut news = Reports::default();
        news.tell(told("state=clear"));
        news.tell(told("state=idle:app=codex"));
        news.tell(told("state=blocked:id=startup/hooks:kind=permission"));
        let blocked = news.iter().find(|r| r.id == "startup/hooks").unwrap();
        assert_eq!(blocked.app.as_deref(), Some("codex"));
    }

    #[test]
    fn a_flood_of_ids_holds_the_most_recent_ones_and_no_more() {
        let mut held = Reports::default();
        let mut news = Reports::default();
        held.hold(told("state=idle"));
        for number in 0..1000 {
            held.hold(told(&format!("state=blocked:id=n{number}")));
            news.tell(told(&format!("state=clear:id=n{number}")));
            // The root goes on changing, so it is never the least recent.
            held.hold(told("state=working"));
        }
        assert_eq!(
            (held.0.len(), news.0.len()),
            (STATUS_REPORTS, STATUS_REPORTS)
        );
        assert!(held.iter().any(|report| report.id.is_empty()));
        assert!(held.iter().any(|report| report.id == "n999"));
    }

    #[test]
    fn a_burst_of_parts_keeps_the_root_and_the_part_that_waits() {
        let mut news = News::default();
        let mut held = holding(&["state=working:app=opencode"]);
        news.tell(told("state=working:app=opencode"));
        held.hold(told("state=blocked:id=asks"));
        for number in 0..STATUS_REPORTS {
            held.hold(told(&format!("state=working:id=ses_{number}")));
            news.tell(told(&format!("state=working:id=ses_{number}")));
        }
        assert_eq!((held.0.len(), news.len()), (STATUS_REPORTS, STATUS_REPORTS));
        assert!(news.into_reports()[0].id.is_empty());
        assert_eq!(held.shown().unwrap().state, PaneState::WaitingForYou);
        held.hold(told("state=clear:id=asks"));
        assert_eq!(held.shown().unwrap().state, PaneState::Working);
    }
}
