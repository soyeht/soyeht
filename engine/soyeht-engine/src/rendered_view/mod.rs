//! The rendered view of a terminal pane (contract 28, ADR 0194).
//!
//! A harness that runs in a terminal pane keeps its own record of the conversation, and the pane's
//! phone draws it from that record. This module binds a pane to its record, follows the record
//! while a client reads it, and answers `pane.view.read`; `soyeht-transcript` does the reading
//! and the decoding.
//!
//! **The binding is never guessed.** Soyeht chooses the session id of the harness it starts in a
//! pane (`TerminalHarnessSession::record_session`), and the record is the file the harness names
//! by that id, or, for a harness that keeps the conversation in a server ([`source::Record`]), the
//! session of that id in the server, listed by the program Soyeht launched. A pane with no such id
//! (a harness the person started themselves in a shell, or a pane made before this existed) is
//! `unbound`, and no record is looked for by its time or title.
//!
//! **Nothing here blocks under the Core lock** (ADR 0079). Looking for the record and reading
//! its new bytes is a step that runs off the lock: the tail moves into the step and comes back with
//! its result, which the lock then applies. A request for a pane whose record is a file reads
//! when the last step is older than the poll interval and answers after it; while a client reads,
//! the tick steps the record on that interval, and tells the clients (`pane.view.changed`) when
//! there is more. A served conversation is listed by the tick alone, in the background, when the
//! pane has written something since the last listing and otherwise on a slow interval. A record
//! nobody reads is not followed, and a served one is not listed once the pane's process is gone.

mod bind;
mod log_told;
mod look;
mod prompt;
mod say;
mod source;
mod unheard;

pub(crate) use prompt::{holds_question, input_sent, person_typed};
pub(crate) use say::{message_accepted, reconcile_on_restart, reported, waits_at_prompt};
pub(crate) use unheard::found as found_running;

use crate::{
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
    model::{self, TerminalInstance},
    offload::Offload,
    streak::{KeyedStreaks, Streak},
    tick_due::Next,
};
use serde_json::Value;
use source::{Looked, Record};
use soyeht_platform::log::{self, Failure as _};
use soyeht_protocol::{
    PaneMode, PaneViewChangedEvent, PaneViewPage, PaneViewReadParams, RenderedViewState, event,
    limits::{RENDERED_VIEW_IDLE_POLL_MS, RENDERED_VIEW_POLL_MS, RENDERED_VIEW_WATCH_SEC},
    method,
};
use soyeht_transcript::{Harness, Served, Source, Step, Tail, View};
use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
    time::Duration,
};

/// The log event of a record that could not be read.
const READ_FAILED: &str = "engine.rendered_view_failed";
/// How long a request waits for a step of the record.
const STEP_TIMEOUT: Duration = Duration::from_secs(10);

/// What the engine holds of the records of the panes.
#[derive(Default)]
pub(crate) struct Service {
    entries: BTreeMap<String, Entry>,
    /// The sessions the harnesses of panes told the engine of (`pane.view.bind`). They are kept in
    /// memory: the harness tells again at its next hook.
    bound: BTreeMap<String, bind::Bound>,
    /// The kind of the last refusal of `pane.view.bind` the log was told of, by pane, so a hook
    /// refused repeatedly says it once per pane.
    refused: BTreeMap<String, String>,
    /// The question each pane's harness waits on (`pane.view.ask`).
    prompts: BTreeMap<String, prompt::Prompt>,
    /// What is known of the screen of each pane's harness, for `pane.view.say`.
    screens: BTreeMap<String, say::Screen>,
    /// The stored terminal messages being typed, confirmed or waited on.
    inbox: say::Inbox,
    /// The harnesses found running when the engine started, of which nothing has been told since.
    unheard: BTreeMap<String, unheard::Unheard>,
    /// The panes whose harness's hooks no longer say which of its dialogs the screen shows.
    unsure: BTreeMap<String, prompt::Unsure>,
    /// The harnesses whose dialog was not seen, so each is logged once until it is seen again.
    unseen: KeyedStreaks,
    /// The panes not looked at for their dialog before this time, for what the last look took.
    resting: BTreeMap<String, i64>,
}

/// One pane's record: what binds it, what has been read of it and what the clients are told.
struct Entry {
    source: Record,
    session: String,
    /// Names this view among the ones the engine had of the pane: a cursor from another is stale.
    epoch: String,
    /// The path the harness said its record has, which the file found by the session's name must
    /// be (`pane.view.bind`).
    reported: Option<PathBuf>,
    /// The record file, once it is found. A served conversation has none.
    path: Option<PathBuf>,
    /// The follower of the record. It is away while a step runs.
    follower: Option<Box<dyn Source>>,
    view: View,
    state: RenderedViewState,
    /// The failures to read the record, which say when to tell the log and how long to wait.
    failures: Streak,
    last_read_ms: i64,
    next_step_ms: i64,
    /// What the last step was taken after. None when the next one owes nothing to the pane's
    /// output: before the first, after a failure and once the view was let go.
    looked: Option<Looked>,
    /// How many steps in a row found nothing new: the look is spaced further apart for each,
    /// up to the idle interval, and a step that finds something starts it again.
    quiet: u32,
    busy: bool,
    /// The record that was being read went away: what its next reading finds starts the view again.
    restart: bool,
    /// The log's length and modification time at the last step that read it.
    log_seen: Option<log_told::Seen>,
}

impl Service {
    /// Whether the harness of the pane waits on a question its hook told.
    pub(crate) fn holds_question(&self, pane_id: &str) -> bool {
        self.prompts.contains_key(pane_id)
    }
}

impl Entry {
    fn new(binding: Binding, now: i64) -> Self {
        Self {
            failures: binding.source.failures(),
            source: binding.source,
            session: binding.session,
            epoch: uuid::Uuid::new_v4().simple().to_string()[..16].to_owned(),
            reported: binding.reported,
            path: None,
            follower: None,
            view: View::default(),
            state: RenderedViewState::Pending,
            last_read_ms: now,
            next_step_ms: now,
            looked: None,
            quiet: 0,
            busy: false,
            restart: false,
            log_seen: None,
        }
    }

    fn matches(&self, binding: &Binding) -> bool {
        self.session == binding.session
            && self.source.same(&binding.source)
            && self.reported == binding.reported
    }
}

/// The inputs of one step: copied under the lock, used with none.
struct Work {
    source: Record,
    session: String,
    /// The view the step is for: a step whose entry was made again meanwhile is let go.
    epoch: String,
    reported: Option<PathBuf>,
    home: Option<PathBuf>,
    path: Option<PathBuf>,
    follower: Option<Box<dyn Source>>,
    /// The log of the harness's process, when the harness names its conversation in one.
    log: Option<PathBuf>,
    log_seen: Option<log_told::Seen>,
}

/// What a step found.
#[derive(Default)]
struct Done {
    path: Option<PathBuf>,
    follower: Option<Box<dyn Source>>,
    found: Found,
    /// The conversation the harness's log names, when it is not the one the step was for.
    logged: Option<String>,
    log_seen: Option<log_told::Seen>,
}

impl Done {
    fn failed(error: io::Error) -> Self {
        Self {
            found: Found::Failed(error),
            ..Self::default()
        }
    }

    fn logged(session: String) -> Self {
        Self {
            logged: Some(session),
            ..Self::default()
        }
    }
}

#[derive(Default)]
enum Found {
    /// The record is not there (yet).
    #[default]
    Nothing,
    /// The server cannot answer now.
    Later,
    Step(Step),
    /// The record could not be read.
    Failed(io::Error),
}

impl Work {
    fn run(mut self) -> Result<Done> {
        // The log comes first: a conversation it names that is not this step's moves the pane.
        if let Some(log) = self.log.as_deref() {
            match log_told::conversation(log, &mut self.log_seen) {
                Ok(Some(session)) if session != self.session => return Ok(Done::logged(session)),
                Ok(_) => {}
                Err(error) => return Ok(Done::failed(error)),
            }
        }
        let log_seen = self.log_seen;
        let mut done = if self.session.is_empty() {
            Done::default()
        } else {
            match self.source.clone() {
                Record::File(harness) => self.read_file(harness),
                Record::Served {
                    harness,
                    program,
                    folder,
                } => self.list(harness, program, folder),
            }
        };
        done.log_seen = log_seen;
        Ok(done)
    }

    /// Reads the new lines of the record file, finding it first when it is not known.
    fn read_file(mut self, harness: &'static Harness) -> Done {
        if self.path.is_none() {
            let Some(home) = self.home.as_deref() else {
                return Done::default();
            };
            match (harness.locate)(home, &self.session) {
                Ok(path) => {
                    if let Some(error) =
                        bind::disagreement(self.reported.as_deref(), path.as_deref())
                    {
                        return Done::failed(error);
                    }
                    self.path = path;
                }
                // A folder of the harness that cannot be read: said, and tried again.
                Err(error) => return Done::failed(error),
            }
        }
        let Some(path) = self.path.clone() else {
            return Done::default();
        };
        let mut follower = self
            .follower
            .take()
            .unwrap_or_else(|| Box::new(Tail::new(path.clone(), harness.decoder)));
        match follower.poll() {
            Ok(step) => Done {
                path: Some(path),
                follower: Some(follower),
                found: Found::Step(step),
                ..Done::default()
            },
            // A record that was there and is gone is looked for again, by its name.
            Err(error) if error.kind() == io::ErrorKind::NotFound => Done::default(),
            Err(error) => Done::failed(error),
        }
    }

    /// Lists the newest messages of the session in the harness's server. The follower is kept
    /// whatever it finds: it knows what it has listed, and starts the view again itself when a
    /// later listing does not follow from that.
    fn list(mut self, harness: &'static Served, program: PathBuf, folder: PathBuf) -> Done {
        let follower = self.follower.take().or_else(|| {
            let environment = source::environment();
            let listing = harness.listing(program, environment, folder, &self.session)?;
            Some(Box::new(listing) as Box<dyn Source>)
        });
        let Some(mut follower) = follower else {
            return Done::default();
        };
        let found = match follower.poll() {
            Ok(step) => Found::Step(step),
            // The server has no such session yet.
            Err(error) if error.kind() == io::ErrorKind::NotFound => Found::Nothing,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => Found::Later,
            Err(error) => Found::Failed(error),
        };
        Done {
            follower: Some(follower),
            found,
            ..Done::default()
        }
    }
}

/// Where a harness keeps its records: the person's home folder (or the test's).
fn record_home(core: &Core) -> Option<PathBuf> {
    core.hooks
        .record_home()
        .or_else(std::env::home_dir)
        .filter(|home| home.is_absolute())
}

/// The terminal process whose binding `connection` presented: only a harness running in a pane may
/// tell the engine of its session or its question. `refusal` says what a connection of no pane may
/// not do.
fn terminal_of(core: &Core, connection: &str, refusal: &'static str) -> Result<TerminalInstance> {
    core.clients
        .get(connection)
        .and_then(|client| client.terminal_instance.clone())
        .ok_or_else(|| errors::forbidden_role(refusal))
}

/// The registry id of the harness a pane runs: the one its process told the engine, else the one
/// Soyeht started in it.
fn harness_of<'a>(core: &'a Core, pane_id: &str) -> Option<&'a str> {
    bind::told_harness(core, pane_id).or_else(|| core.terminal_harnesses.get(pane_id)?.harness.id())
}

/// What a pane's rendered view reads: the harness, the id of its session and the path it said.
#[derive(Clone)]
struct Binding {
    source: Record,
    session: String,
    reported: Option<PathBuf>,
}

/// The record `pane_id` is bound to: what its harness told the engine of the session it runs
/// now (while it is the process that told), else the session id Soyeht started it with.
fn record_binding(core: &Core, pane_id: &str) -> Option<Binding> {
    if let Some(told) = bind::told(core, pane_id) {
        return Some(told);
    }
    let session = core.terminal_harnesses.get(pane_id)?;
    let spawn = &session.spawn;
    let source = Record::of(session.harness.id()?, &spawn.argv, &spawn.cwd)?;
    // A harness that names its conversation in its log has none until the log says (an empty
    // session: the step reads the log).
    let chosen = session
        .record_session()
        .map(str::to_owned)
        .or_else(|| session.conversation_log().map(|_| String::new()))?;
    Some(Binding {
        source,
        session: chosen,
        reported: None,
    })
}

/// The time between two looks at a record that gave nothing new `quiet` times in a row: the poll
/// interval, doubled for each, up to the idle interval. A record that is not there is looked for
/// as slowly.
fn poll_ms(quiet: u32) -> i64 {
    let interval = (RENDERED_VIEW_POLL_MS << quiet.min(2)).min(RENDERED_VIEW_IDLE_POLL_MS);
    interval as i64
}

/// Takes the work of the next step of `pane_id`'s record, and marks the entry busy.
fn begin_step(core: &mut Core, pane_id: &str) -> Option<Work> {
    let home = record_home(core);
    let output = output_of(core, pane_id);
    let now = core.now_ms();
    let log = core
        .terminal_harnesses
        .get(pane_id)
        .and_then(|session| session.conversation_log())
        .map(Path::to_path_buf);
    let entry = core.rendered_views().entries.get(pane_id)?;
    if entry.busy || !entry.source.readable(core, pane_id) {
        return None;
    }
    let entry = core.rendered_views_mut().entries.get_mut(pane_id)?;
    entry.busy = true;
    entry.next_step_ms = now.saturating_add(entry.source.interval_ms(entry.quiet));
    entry.looked = Some(Looked { output, at_ms: now });
    Some(Work {
        source: entry.source.clone(),
        session: entry.session.clone(),
        epoch: entry.epoch.clone(),
        reported: entry.reported.clone(),
        home,
        path: entry.path.clone(),
        follower: entry.follower.take(),
        log,
        log_seen: entry.log_seen,
    })
}

/// Puts a step's findings into the pane's view, and tells the clients when what they show
/// changed.
fn finish_step(core: &mut Core, pane_id: &str, epoch: &str, done: Result<Done>) -> Result<()> {
    let now = core.now_ms();
    let Some(entry) = core
        .rendered_views_mut()
        .entries
        .get_mut(pane_id)
        .filter(|entry| entry.epoch == epoch)
    else {
        return Ok(());
    };
    entry.busy = false;
    let before = (entry.state.clone(), entry.view.last_seq());
    // A step that did not run (it timed out) keeps what was known and tries again.
    let Ok(done) = done else {
        return Ok(());
    };
    // The harness's log names another conversation than the step was for: the pane is bound to it
    // from now on, and its view starts again for it.
    if let Some(session) = done.logged {
        // Only a harness with a record file names its conversation in a log.
        let Record::File(harness) = entry.source else {
            return Ok(());
        };
        return bind::adopt(core, pane_id, harness, session);
    }
    // A record that was there and is not any more: what comes under its name is another one.
    entry.restart |= entry.path.is_some() && done.path.is_none();
    entry.path = done.path;
    entry.follower = done.follower;
    entry.log_seen = done.log_seen;
    match done.found {
        Found::Nothing => {
            entry.quiet = entry.quiet.saturating_add(1);
            entry.state = RenderedViewState::Pending;
        }
        // What the view held stays, and so does what it said of its state.
        Found::Later => entry.quiet = entry.quiet.saturating_add(1),
        Found::Failed(error) => {
            entry.quiet = entry.quiet.saturating_add(1);
            entry.state = RenderedViewState::Unreadable;
            // The retries of a failure follow its own waits, whatever the pane writes.
            entry.looked = None;
            if entry.failures.fail(&error.failure_kind()) {
                log::failure(READ_FAILED, &error);
            }
            entry.next_step_ms = entry
                .next_step_ms
                .max(now.saturating_add(entry.failures.next_delay_ms()));
        }
        Found::Step(step) => {
            entry.state = RenderedViewState::Live;
            entry.failures.succeed();
            if step.more {
                entry.next_step_ms = now;
                entry.looked = None;
            }
            let reset = step.reset || std::mem::take(&mut entry.restart);
            let nothing = step.drafts.is_empty() && step.ignored == 0 && !reset;
            if nothing {
                entry.quiet = entry.quiet.saturating_add(1);
            } else {
                // The first thing new after a quiet stretch brings the next look back to the
                // poll interval, not the idle one it was already waiting for.
                entry.quiet = 0;
                entry.next_step_ms = entry
                    .next_step_ms
                    .min(now.saturating_add(entry.source.interval_ms(0)));
            }
            entry
                .view
                .apply(step.drafts, step.ignored, reset, step.earlier);
        }
    }
    // A record that was replaced took the question of the pane with it: it is shown again.
    prompt::show(core, pane_id);
    tell(core, pane_id, Some(before))
}

/// What the clients are told of a pane's view: its state and its newest `seq`.
fn seen(core: &Core, pane_id: &str) -> Option<(RenderedViewState, u64)> {
    let entry = core.rendered_views().entries.get(pane_id)?;
    Some((entry.state.clone(), entry.view.last_seq()))
}

/// Tells the clients that the view of `pane_id` changed since `before` (what [`seen`] gave).
fn tell(core: &mut Core, pane_id: &str, before: Option<(RenderedViewState, u64)>) -> Result<()> {
    let Some(after) = seen(core, pane_id) else {
        return Ok(());
    };
    if before.as_ref() != Some(&after) {
        let changed = PaneViewChangedEvent {
            pane_id: pane_id.to_owned(),
            state: after.0,
            last_seq: after.1.to_string(),
        };
        core.transient_event(event::PANE_VIEW_CHANGED, model::to_value(&changed)?)?;
    }
    Ok(())
}

/// The tick: follows the records clients read, at most once per poll interval, and forgets
/// the panes that closed or no longer hold the session the entry was made for.
pub(crate) fn advance(core: &mut Core) -> Result<()> {
    bind::forget_stale(core);
    prompt::forget_stale(core);
    say::forget_stale(core);
    look::offer(core);
    say::offer(core);
    unheard::offer(core);
    let now = core.now_ms();
    let live: Vec<String> = core.rendered_views().entries.keys().cloned().collect();
    for id in live {
        let current = record_binding(core, &id);
        let open = core.panes.get(&id).is_some_and(|pane| !pane.stored.closed);
        let keep = open
            && core.rendered_views().entries.get(&id).is_some_and(|entry| {
                current
                    .as_ref()
                    .is_some_and(|binding| entry.matches(binding))
            });
        if !keep {
            core.rendered_views_mut().entries.remove(&id);
            continue;
        }
        forget_idle(core, &id, now);
        let key = format!("rendered.view:{id}");
        if due(core, &id, now)
            && core.background.accepts(&key)
            && let Some(work) = begin_step(core, &id)
        {
            // A listing may take its whole deadline: it holds none of the shared workers.
            if matches!(work.source, Record::Served { .. }) {
                core.background.run_alone(&key);
            }
            let epoch = work.epoch.clone();
            let pane_id = id.clone();
            let spawned = core.spawn_background(
                key,
                move || work.run(),
                move |core, done| finish_step(core, &pane_id, &epoch, done),
            );
            if let Err(error) = spawned {
                // The step never ran: the entry is free to be stepped again.
                if let Some(entry) = core.rendered_views_mut().entries.get_mut(&id) {
                    entry.busy = false;
                }
                return Err(error);
            }
        }
    }
    Ok(())
}

/// Lets go of what a record nobody reads any more holds in memory: its view and its follower. The
/// view starts again (so the next client that reads is told to take the page whole) and is
/// `pending` until its next step.
fn forget_idle(core: &mut Core, id: &str, now: i64) {
    if let Some(entry) = core.rendered_views_mut().entries.get_mut(id)
        && !entry.busy
        && (entry.follower.is_some() || entry.view.holds())
        && now - entry.last_read_ms >= (RENDERED_VIEW_WATCH_SEC as i64) * 1000
    {
        entry.follower = None;
        entry.looked = None;
        entry.view.apply(Vec::new(), 0, true, false);
        entry.state = RenderedViewState::Pending;
    }
}

/// Whether the record of `id` is read by a client and is due for a step.
fn due(core: &Core, id: &str, now: i64) -> bool {
    core.rendered_views()
        .entries
        .get(id)
        .is_some_and(|entry| now >= due_ms(core, id, entry) && followed(core, id, entry, now))
}

/// When the next step of `entry` is worth taking ([`Record::due_ms`]).
fn due_ms(core: &Core, id: &str, entry: &Entry) -> i64 {
    let output = output_of(core, id);
    entry
        .source
        .due_ms(entry.next_step_ms, entry.looked, output)
}

/// How much of the pane's output the engine has taken in.
fn output_of(core: &Core, id: &str) -> u64 {
    core.panes
        .get(id)
        .map_or(0, |pane| pane.screen.next_offset())
}

/// Whether the record of `id` is one the tick steps: a client reads it, no step of it runs, and it
/// may be looked at.
fn followed(core: &Core, id: &str, entry: &Entry, now: i64) -> bool {
    !entry.busy
        && now - entry.last_read_ms < (RENDERED_VIEW_WATCH_SEC as i64) * 1000
        && entry.source.readable(core, id)
}

/// When the tick must run for the records: the soonest step of a record a client reads.
pub(crate) fn dues(core: &Core, next: &mut Next, now: i64) {
    look::dues(core, next, now);
    say::dues(core, next, now);
    unheard::dues(core, next, now);
    for (id, entry) in &core.rendered_views().entries {
        if followed(core, id, entry, now) {
            next.at_ms(now, due_ms(core, id, entry));
        }
    }
}

/// What the view service holds of a pane that closed: the last refusal its hook was logged for.
pub(crate) fn forget_pane(core: &mut Core, pane_id: &str) {
    say::close_pane(core, pane_id);
    let service = core.rendered_views_mut();
    service.refused.remove(pane_id);
    service.prompts.remove(pane_id);
    service.screens.remove(pane_id);
    service.unsure.remove(pane_id);
}

/// Whether `name` is one of the methods of the rendered view.
pub(crate) fn handles(name: &str) -> bool {
    matches!(
        name,
        method::PANE_VIEW_READ
            | method::PANE_VIEW_BIND
            | method::PANE_VIEW_ASK
            | method::PANE_VIEW_ANSWER
            | method::PANE_VIEW_SAY
    )
}

/// Answers the method `name`, one of those [`handles`] names.
pub(crate) fn request(
    core: &mut Core,
    connection: &str,
    name: &str,
    params: &Value,
) -> Result<Outcome> {
    match name {
        method::PANE_VIEW_READ => read(core, params),
        method::PANE_VIEW_BIND => bind::bind(core, connection, params).map(Outcome::Reply),
        method::PANE_VIEW_ASK => prompt::ask(core, connection, params).map(Outcome::Reply),
        method::PANE_VIEW_ANSWER => look::answer(core, connection, params),
        method::PANE_VIEW_SAY => say::say(core, connection, params),
        _ => Err(errors::invalid("Method unavailable")),
    }
}

/// The open terminal pane `pane_id`: only one of those has a rendered view.
fn terminal_pane<'a>(core: &'a Core, pane_id: &str) -> Result<&'a soyeht_protocol::Pane> {
    let pane = core
        .pane(pane_id)
        .map_err(|_| errors::invalid("Unknown pane"))?;
    if pane.stored.closed || pane.stored.pane.mode != PaneMode::Terminal {
        return Err(errors::invalid("Only a terminal pane has a rendered view"));
    }
    Ok(&pane.stored.pane)
}

/// Gives `pane_id` the entry of the conversation it is bound to now; false when it has none.
fn ensure_entry(core: &mut Core, pane_id: &str) -> bool {
    let Some(binding) = record_binding(core, pane_id) else {
        core.rendered_views_mut().entries.remove(pane_id);
        return false;
    };
    let now = core.now_ms();
    let entry = core
        .rendered_views_mut()
        .entries
        .entry(pane_id.to_owned())
        .or_insert_with(|| Entry::new(binding.clone(), now));
    if !entry.matches(&binding) {
        *entry = Entry::new(binding, now);
    }
    entry.last_read_ms = now;
    true
}

/// `pane.view.read`.
fn read(core: &mut Core, params: &Value) -> Result<Outcome> {
    let read: PaneViewReadParams = model::typed_params(params)?;
    terminal_pane(core, &read.pane_id)?;
    let after = read
        .after_seq
        .as_deref()
        .map(|after| {
            after
                .parse::<u64>()
                .map_err(|_| errors::invalid("afterSeq must be a number"))
        })
        .transpose()?;
    let ask = Ask {
        after,
        epoch: read.epoch,
        limit: read.limit.map(|limit| limit as usize),
    };
    if !ensure_entry(core, &read.pane_id) {
        return Ok(Outcome::Reply(view_page(core, &read.pane_id, ask)?));
    }
    let now = core.now_ms();
    // A file that is due is read for the reply. A listing is a process that may take its whole
    // deadline: the tick runs it, and the change event brings the client back.
    let due = core
        .rendered_views()
        .entries
        .get(&read.pane_id)
        .is_some_and(|entry| matches!(entry.source, Record::File(_)) && now >= entry.next_step_ms);
    let Some(work) = due.then(|| begin_step(core, &read.pane_id)).flatten() else {
        // A view that was let go and has no step to take holds the question its harness waits on.
        prompt::show(core, &read.pane_id);
        return Ok(Outcome::Reply(view_page(core, &read.pane_id, ask)?));
    };
    let (pane_id, epoch) = (read.pane_id, work.epoch.clone());
    Ok(Outcome::Offload(
        Offload::new(
            "Reading the harness record timed out",
            STEP_TIMEOUT,
            move || work.run(),
            move |core, done| {
                finish_step(core, &pane_id, &epoch, done)?;
                // The pane may have closed, or been bound to another conversation, meanwhile.
                terminal_pane(core, &pane_id)?;
                ensure_entry(core, &pane_id);
                prompt::show(core, &pane_id);
                Ok(Outcome::Reply(view_page(core, &pane_id, ask)?))
            },
        )
        .concurrent(),
    ))
}

/// What a client asked of a page: its cursor (the `afterSeq` and the `epoch` of the page it came
/// from) and how many items.
struct Ask {
    after: Option<u64>,
    epoch: Option<String>,
    limit: Option<usize>,
}

/// The `epoch` of a page of a pane the engine holds no view of.
const NO_EPOCH: &str = "0";

/// The page a client reads, from what the engine holds.
fn view_page(core: &Core, pane_id: &str, ask: Ask) -> Result<Value> {
    let page = match core.rendered_views().entries.get(pane_id) {
        Some(entry) => {
            // A cursor is the pair: one from another view of this pane (the engine started it
            // anew, so its numbers mean nothing here) takes the page whole.
            let foreign = ask.after.is_some() && ask.epoch.as_deref() != Some(entry.epoch.as_str());
            let held = entry.view.page(ask.after.filter(|_| !foreign), ask.limit);
            PaneViewPage {
                pane_id: pane_id.to_owned(),
                harness: Some(entry.source.id().to_owned()),
                state: entry.state.clone(),
                epoch: entry.epoch.clone(),
                reset: foreign || held.reset,
                ..filled(held)
            }
        }
        None => PaneViewPage {
            pane_id: pane_id.to_owned(),
            harness: None,
            state: RenderedViewState::Unbound,
            ..filled(View::default().page(ask.after, ask.limit))
        },
    };
    let (reports_questions, started, idle) = say::gates(core, pane_id);
    model::to_value(&PaneViewPage {
        reports_questions: Some(reports_questions),
        started: Some(started),
        idle: Some(idle),
        ..page
    })
}

/// A page of the view as the wire has it; the caller sets the pane, the harness and the state.
fn filled(page: soyeht_transcript::Page) -> PaneViewPage {
    PaneViewPage {
        pane_id: String::new(),
        harness: None,
        state: RenderedViewState::Pending,
        epoch: NO_EPOCH.into(),
        items: page.items,
        last_seq: page.last_seq.to_string(),
        has_more: page.has_more,
        earlier: page.earlier,
        reset: page.reset,
        ignored_records: page.ignored,
        reports_questions: None,
        started: None,
        idle: None,
    }
}

#[cfg(test)]
mod tests;
