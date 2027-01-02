//! The browser host of this client: what the engine's `web.command` asks of the page of a web
//! pane, answered the way the Mac client answers it (ADR 0055). The engine routes an agent's
//! `web_snapshot` and `web_screenshot` here; this module reads the page and the window's web
//! view does the drawing.
//!
//! The page is reached through two small traits ([`Pages`], [`Page`]) so every rule here is a
//! plain unit test with a page of its own: the access modes of the engine, the byte budgets of
//! the contract, the errors the engine accepts from a host.

mod badge;
mod handoff;
mod picture;
mod read;
mod read_content;
mod script;
mod snapshot;
mod stitch;

use serde_json::{Value, json};
use soyeht_protocol::{
    AttachmentRef, ErrorData, ErrorKind, RpcError, WebCommandKind, WebCommandParams,
    WebCommandResult, error_code,
};
use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Condvar, Mutex, PoisonError},
    time::{Duration, Instant},
};
use uuid::Uuid;

pub use badge::Badge;
pub use handoff::{Handoff, PersonInput};
pub use picture::Picture;

/// The key the engine adds to the arguments of a command: who is asking, and what the session may
/// do (`engine/soyeht-engine/src/web/permissions.rs`).
const ACCESS_KEY: &str = "_soyehtAccess";
/// The refusal when the pane is no longer on the site the engine allowed the command for.
const SITE_CHANGED: &str = "The page changed to another site; read it again.";

/// How often a wait looks at the page again.
const WAIT_POLL: Duration = Duration::from_millis(250);
/// A page that has not changed for this long is idle.
const IDLE_FOR: Duration = Duration::from_millis(500);
/// How long a command waits for the page of a pane the engine has just announced: the engine sends
/// a navigation in the same breath as the pane's creation, and the window makes the page when it
/// applies that event, on its own thread.
const PAGE_WAIT: Duration = Duration::from_secs(5);
/// How often the wait for a page looks for it.
const PAGE_POLL: Duration = Duration::from_millis(25);

/// What a host refuses with. The engine accepts these four kinds from a host and no other.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostError {
    Stale(&'static str),
    HumanTookOver(&'static str),
    NavigationRefused(&'static str),
    Internal(&'static str),
}

impl HostError {
    fn rpc(&self) -> RpcError {
        let (kind, message) = match self {
            Self::Stale(message) => (ErrorKind::StaleReference, message),
            Self::HumanTookOver(message) => (ErrorKind::HumanTookOver, message),
            Self::NavigationRefused(message) => (ErrorKind::NavigationRefused, message),
            Self::Internal(message) => (ErrorKind::InternalError, message),
        };
        RpcError {
            code: error_code(&kind),
            message: (*message).to_owned(),
            data: ErrorData {
                kind,
                detail: None,
                retry_after_sec: None,
                move_reason: None,
                side: None,
            },
        }
    }
}

/// Where a navigation goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Url(String),
    Back,
    Forward,
    Reload,
    ReloadIgnoringCache,
}

/// What the page says of itself.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PageInfo {
    pub url: String,
    pub title: String,
    pub loading: bool,
}

/// One web pane's page, as the host uses it. Every call may block: the host calls from its own
/// threads, never from the interface.
pub trait Page: Send + Sync {
    fn incognito(&self) -> bool;
    fn navigate(&self, target: &Target) -> Result<(), HostError>;
    fn info(&self) -> PageInfo;
    /// How many navigations the page has begun, counted from the pane's stored generation.
    fn generation(&self) -> u64;
    /// Runs `source` where the page cannot see it and returns its value as text.
    fn run_script(&self, source: &str) -> Result<String, HostError>;
    /// The engine's own picture of what the pane shows.
    fn picture(&self) -> Result<Picture, HostError>;
    /// One scroll of the wheel at a point of the page, `lines` of it, positive going down: what
    /// a person's wheel does.
    fn wheel(&self, x: f64, y: f64, lines: f64);
    /// Who has the pane.
    fn handoff(&self) -> &Handoff;
    fn has_cookies(&self, url: &str) -> Result<bool, HostError>;
    /// The address the page is loading while navigating to another address.
    fn loading_url(&self) -> Option<String>;
}

/// The pages of the window, found by the pane that shows them.
pub trait Pages: Send + Sync {
    fn page(&self, pane_id: &str) -> Option<Arc<dyn Page>>;
}

/// What a command answers: the result for the engine, and the picture that goes before it.
#[derive(Debug)]
pub struct Outcome {
    pub result: Result<WebCommandResult, RpcError>,
    pub attachment: Option<(AttachmentRef, Vec<u8>)>,
}

impl Outcome {
    fn ok(pane_id: &str, value: Value) -> Self {
        Self {
            result: Ok(WebCommandResult {
                pane_id: pane_id.to_owned(),
                value: Some(value),
                cookies_present: None,
            }),
            attachment: None,
        }
    }

    fn refused(error: &HostError) -> Self {
        Self {
            result: Err(error.rpc()),
            attachment: None,
        }
    }
}

/// Answers `web.command`.
pub struct Host {
    pages: Arc<dyn Pages>,
    page_wait: Duration,
    turns: Turns,
}

/// The engine's note in the arguments of a command: who asks, and whether it is a person's act.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Access {
    session: Session,
    /// The engine's own reload of a project page (contract 11, section 5b), and no other command:
    /// no act of a person. This host does nothing for a person's command but skip the hand-off
    /// check (it selects no pane, raises no window and moves no focus), so a background command
    /// does that much and no more: it never marks the pane as the person's, and it goes even
    /// while the person has the pane.
    background: bool,
    /// The site the engine decided on for an agent command, if present.
    site: Option<String>,
}

impl Access {
    /// Whether an agent asks. The engine's own command is no agent's and no person's.
    fn is_agents(&self) -> bool {
        self.session != Session::Human && !self.background
    }
}

/// Who may do what in the session, from the engine's own note in the arguments.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Session {
    /// The person asked: no permission question.
    Human,
    /// A private pane: nothing of the profile is in it.
    Incognito,
    /// An agent has not been allowed to use the profile's cookies yet: the host says whether
    /// the page's site has any before it does anything.
    Probe,
    /// The agent was allowed.
    Granted,
}

impl Host {
    pub fn new(pages: Arc<dyn Pages>) -> Self {
        Self {
            pages,
            page_wait: PAGE_WAIT,
            turns: Turns::default(),
        }
    }

    /// The page of a pane, waiting for the window to make it when the engine has only just
    /// announced the pane.
    fn page_of(&self, pane_id: &str) -> Result<Arc<dyn Page>, HostError> {
        let deadline = Instant::now() + self.page_wait;
        loop {
            if let Some(page) = self.pages.page(pane_id) {
                return Ok(page);
            }
            if Instant::now() >= deadline {
                return Err(HostError::Internal("The web pane is unavailable."));
            }
            std::thread::sleep(PAGE_POLL);
        }
    }

    /// What the host answers a request it cannot read.
    pub fn refusal(message: &'static str) -> Outcome {
        Outcome::refused(&HostError::Internal(message))
    }

    pub fn execute(&self, params: &WebCommandParams) -> Outcome {
        match self.run(params) {
            Ok(outcome) => outcome,
            Err(error) => Outcome::refused(&error),
        }
    }

    fn run(&self, params: &WebCommandParams) -> Result<Outcome, HostError> {
        let page = self.page_of(&params.pane_id)?;
        let access = access(&params.command, &params.args, page.incognito())?;
        // An agent drives only a pane the person has not taken. A cookie probe does not drive the
        // pane until cookies are known to be absent, so it does not mark the pane as used yet.
        if access.session == Session::Probe {
            if page.handoff().person_has_control() {
                return Err(Handoff::took_over());
            }
        } else if access.is_agents() {
            page.handoff().agent_may_drive()?;
        }
        // The site first: the cookies of another one are not what the person is asked about.
        let deadline = Instant::now() + Duration::from_millis(u64::from(params.timeout_ms));
        let site = access.site.as_deref();
        wait_for_site(page.as_ref(), site, deadline)?;
        if access.session == Session::Probe {
            let host_url = probe_url(&params.args, &page);
            // When cookie presence cannot be read, treat the site as signed in so the person is
            // asked before the agent proceeds.
            if let Some(url) = host_url
                && !matches!(page.has_cookies(&url), Ok(false))
            {
                return Ok(Outcome {
                    result: Ok(WebCommandResult {
                        pane_id: params.pane_id.clone(),
                        value: None,
                        cookies_present: Some(true),
                    }),
                    attachment: None,
                });
            }
            let mut outcome = self.perform(&page, params, &access, deadline)?;
            if let Ok(result) = &mut outcome.result {
                result.cookies_present = Some(false);
            }
            return Ok(outcome);
        }
        self.perform(&page, params, &access, deadline)
    }

    fn perform(
        &self,
        page: &Arc<dyn Page>,
        params: &WebCommandParams,
        access: &Access,
        deadline: Instant,
    ) -> Result<Outcome, HostError> {
        let _turn = if takes_turn(&params.command, &params.args) {
            Some(self.turns.acquire(&params.pane_id, deadline, || {
                if access.is_agents() && page.handoff().person_has_control() {
                    return Err(Handoff::took_over());
                }
                Ok(())
            })?)
        } else {
            None
        };
        if access.is_agents() {
            page.handoff().agent_may_drive()?;
        }
        let site = access.site.as_deref();
        check_site(page.as_ref(), site)?;
        if params.command == WebCommandKind::Navigate {
            page.navigate(&target(&params.args)?)?;
            return Ok(Outcome::ok(&params.pane_id, json!({"accepted": true})));
        }
        let generation = page.generation();
        let outcome = act(page, params, access, deadline).map_err(|error| match error {
            // The web view drops what it was doing when the page begins to leave.
            HostError::Internal(_) if page.generation() != generation => {
                HostError::Stale("The page navigated during the command.")
            }
            error => error,
        })?;
        check_site(page.as_ref(), site)?;
        Ok(outcome)
    }
}

/// Runs a command that reads the page or moves it, without leaving it.
fn act(
    page: &Arc<dyn Page>,
    params: &WebCommandParams,
    access: &Access,
    deadline: Instant,
) -> Result<Outcome, HostError> {
    let pane = params.pane_id.as_str();
    Ok(match params.command {
        WebCommandKind::Snapshot => snapshot::take(page.as_ref(), pane, &params.args)?,
        WebCommandKind::Read => read::read(
            page.as_ref(),
            pane,
            &params.args,
            remaining_ms(deadline),
            access.is_agents(),
        )?,
        WebCommandKind::Screenshot if flag(&params.args, "fullPage") => read::full_page(
            page.as_ref(),
            pane,
            remaining_ms(deadline),
            access.is_agents(),
        )?,
        WebCommandKind::Screenshot => {
            let (reference, bytes) = picture::screenshot(&page.picture()?)?;
            let mut outcome = Outcome::ok(pane, json!({"image": reference}));
            outcome.attachment = Some((reference, bytes));
            outcome
        }
        WebCommandKind::Scroll => {
            script::run(page.as_ref(), &script::scroll(&params.args))?;
            Outcome::ok(pane, json!({"completed": true}))
        }
        WebCommandKind::Wait => {
            let wait = script::Wait::from_args(&params.args);
            let matched = wait_for(page.as_ref(), &wait, deadline, access)?;
            Outcome::ok(pane, json!({"matched": matched}))
        }
        _ => {
            return Err(HostError::Internal(
                "The web command is not implemented in this client yet.",
            ));
        }
    })
}

/// Whether the page is ready for a command aimed at `site`, still navigating to it, or elsewhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SiteCheck {
    /// The page is on `site` and not leaving it (or the command carries no `site`).
    Ready,
    /// Another page is still shown, while a navigation to `site` is in flight.
    Arriving,
    /// The page is on another site (or leaving `site`) with no load to `site`.
    Mismatch,
}

/// Evaluates the page's current and loading addresses against the command's expected `site`.
fn site_check(page: Option<&str>, loading: Option<&str>, site: Option<&str>) -> SiteCheck {
    let Some(expected) = site else {
        return SiteCheck::Ready;
    };
    let expected = expected.to_ascii_lowercase();
    // What follows the path may hold characters that `host_of` refuses.
    let matches = |address: &str| {
        let place = address.split(['?', '#']).next().unwrap_or_default();
        soyeht_protocol::web::host_of(place).is_some_and(|host| host == expected)
    };
    if page.is_some_and(matches) {
        if loading.is_none_or(matches) {
            SiteCheck::Ready
        } else {
            SiteCheck::Mismatch
        }
    } else if loading.is_some_and(matches) {
        SiteCheck::Arriving
    } else {
        SiteCheck::Mismatch
    }
}

fn page_site_check(page: &dyn Page, site: Option<&str>) -> SiteCheck {
    let info = page.info();
    let current = (!info.url.is_empty()).then_some(info.url.as_str());
    let loading = page.loading_url();
    site_check(current, loading.as_deref(), site)
}

fn check_site(page: &dyn Page, site: Option<&str>) -> Result<(), HostError> {
    if page_site_check(page, site) != SiteCheck::Ready {
        return Err(HostError::Stale(SITE_CHANGED));
    }
    Ok(())
}

/// Waits for `site` to commit while the page is navigating to it, up to `deadline`. Any other
/// mismatch is refused at once.
fn wait_for_site(page: &dyn Page, site: Option<&str>, deadline: Instant) -> Result<(), HostError> {
    loop {
        match page_site_check(page, site) {
            SiteCheck::Ready => return Ok(()),
            SiteCheck::Mismatch => return Err(HostError::Stale(SITE_CHANGED)),
            SiteCheck::Arriving => {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return Err(HostError::Stale(SITE_CHANGED));
                }
                std::thread::sleep(PAGE_POLL.min(remaining));
            }
        }
    }
}

fn remaining_ms(deadline: Instant) -> u32 {
    u32::try_from(
        deadline
            .saturating_duration_since(Instant::now())
            .as_millis(),
    )
    .unwrap_or(u32::MAX)
}

fn access(command: &WebCommandKind, args: &Value, incognito: bool) -> Result<Access, HostError> {
    let note = args.get(ACCESS_KEY);
    let mode = note
        .and_then(|access| access.get("session"))
        .and_then(Value::as_str);
    let session = match mode {
        Some("human") => Session::Human,
        Some("incognito") if incognito => Session::Incognito,
        Some("probe") if !incognito => Session::Probe,
        Some("granted") if !incognito => Session::Granted,
        _ => return Err(HostError::Internal("The web command access is invalid.")),
    };
    // The note counts for one command only: the engine's own reload of a project page. On any
    // other command it is ignored, so the command is what its session says it is.
    let background = note
        .and_then(|access| access.get("background"))
        .and_then(Value::as_bool)
        == Some(true)
        && matches!(command, WebCommandKind::Navigate)
        && matches!(target(args), Ok(Target::Reload));
    // The engine sends its own command with the session of a person, with no agent to ask about.
    if background && session != Session::Human {
        return Err(HostError::Internal("The web command access is invalid."));
    }
    let site = note
        .and_then(|access| access.get("site"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    Ok(Access {
        session,
        background,
        site,
    })
}

/// The address whose cookies a probe asks about: the one a navigation goes to, else any in-flight
/// load, else the page's current address.
fn probe_url(args: &Value, page: &Arc<dyn Page>) -> Option<String> {
    args.get("url")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .or_else(|| page.loading_url())
        .or_else(|| Some(page.info().url).filter(|url| !url.is_empty()))
}

fn target(args: &Value) -> Result<Target, HostError> {
    if let Some(url) = args.get("url").and_then(Value::as_str) {
        return Ok(Target::Url(url.to_owned()));
    }
    match args.get("action").and_then(Value::as_str) {
        Some("back") => Ok(Target::Back),
        Some("forward") => Ok(Target::Forward),
        Some("reload") => Ok(Target::Reload),
        Some("reload_ignoring_cache") => Ok(Target::ReloadIgnoringCache),
        _ => Err(HostError::NavigationRefused(
            "The navigation target is invalid.",
        )),
    }
}

fn flag(args: &Value, name: &str) -> bool {
    args.get(name).and_then(Value::as_bool) == Some(true)
}

/// Looks at the page until its conditions hold or `deadline` passes.
fn wait_for(
    page: &dyn Page,
    wait: &script::Wait,
    deadline: Instant,
    access: &Access,
) -> Result<bool, HostError> {
    let site = access.site.as_deref();
    let mut quiet_since = Instant::now();
    let mut last = page.info();
    loop {
        if access.is_agents() {
            page.handoff().agent_may_drive()?;
        }
        check_site(page, site)?;
        let info = page.info();
        if info != last {
            quiet_since = Instant::now();
            last = info;
        }
        let idle = !last.loading && quiet_since.elapsed() >= IDLE_FOR;
        if wait.holds(page, idle)? {
            return Ok(true);
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Ok(false);
        }
        std::thread::sleep(WAIT_POLL.min(remaining));
    }
}

/// An attachment's name for the engine: a new identity, the PNG's size and the fixed name the
/// engine requires.
fn attachment(bytes: &[u8]) -> AttachmentRef {
    AttachmentRef {
        attachment_id: Uuid::new_v4().to_string(),
        mime_type: "image/png".to_owned(),
        name: "screenshot.png".to_owned(),
        bytes: bytes.len().to_string(),
    }
}

/// The limit of a web response's text, in bytes.
fn clip(text: &str, limit: usize) -> &str {
    if text.len() <= limit {
        return text;
    }
    let mut end = limit;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// Commands that move or walk the whole page take turns per pane; commands that only inspect
/// the current state wait for nobody.
fn takes_turn(command: &WebCommandKind, args: &Value) -> bool {
    matches!(
        command,
        WebCommandKind::Navigate | WebCommandKind::Read | WebCommandKind::Scroll
    ) || (matches!(command, WebCommandKind::Screenshot) && flag(args, "fullPage"))
}

/// Per-pane FIFO turn queue for commands that move or walk the whole page.
#[derive(Default)]
struct Turns {
    state: Mutex<TurnState>,
    ready: Condvar,
}

#[derive(Default)]
struct TurnState {
    next: u64,
    lines: HashMap<String, VecDeque<u64>>,
}

struct Turn<'a> {
    turns: &'a Turns,
    pane_id: String,
    ticket: u64,
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        let mut state = self
            .turns
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(line) = state.lines.get_mut(&self.pane_id) {
            if let Some(position) = line.iter().position(|&ticket| ticket == self.ticket) {
                line.remove(position);
            }
            if line.is_empty() {
                state.lines.remove(&self.pane_id);
            }
        }
        self.turns.ready.notify_all();
    }
}

impl Turns {
    fn acquire(
        &self,
        pane_id: &str,
        deadline: Instant,
        check: impl Fn() -> Result<(), HostError>,
    ) -> Result<Turn<'_>, HostError> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.next = state.next.wrapping_add(1);
        let ticket = state.next;
        state
            .lines
            .entry(pane_id.to_owned())
            .or_default()
            .push_back(ticket);
        let turn = Turn {
            turns: self,
            pane_id: pane_id.to_owned(),
            ticket,
        };
        loop {
            if is_front(&state, pane_id, ticket) {
                return Ok(turn);
            }
            drop(state);
            check()?;
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(HostError::Internal("The web command timed out."));
            }
            state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            (state, _) = self
                .ready
                .wait_timeout(state, PAGE_POLL.min(remaining))
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

fn is_front(state: &TurnState, pane_id: &str, ticket: u64) -> bool {
    state
        .lines
        .get(pane_id)
        .and_then(VecDeque::front)
        .is_some_and(|&front| front == ticket)
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod turn_tests;
