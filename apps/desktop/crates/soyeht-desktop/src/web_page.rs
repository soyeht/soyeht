//! The pages of the window's web panes: one system web view for each pane the engine holds, made
//! when the pane first shows up and dropped when it closes. The window draws them, and the
//! engine's agents read them through the host of `soyeht_client::web_host`, which finds them
//! here by pane (ADR 0110).

use soyeht_client::web_host::{
    Handoff, HostError, Page, PageInfo, Pages, PersonInput, Picture, Target,
};
use soyeht_protocol::{Pane, limits, web::same_origin};
use soyeht_webview::{
    Backend, Error, Frame, Modifiers, Navigation, PageLimit, PageState, Placement, ScrollInput,
    ViewOptions, ViewSink, ViewUpdate, WebView,
};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

/// The size a page lays out for before its pane has been drawn once.
const FIRST_SIZE: (u32, u32) = (1024, 768);

/// What a page tells the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Signal {
    /// The page for this pane is ready to draw.
    Created(String),
    /// A new picture of the page is ready.
    Frame(String),
    /// The page's address, title or loading changed.
    State(String),
    /// The page's `<select>` list opened or closed.
    OptionMenu(String),
    /// The person worked in the page's own window: focus its surface in the app.
    Person(String),
}

/// Tracks the last address synced from the page and in-flight submitted navigations so a draft
/// stays across focus changes while the page does not move, submitted addresses are not
/// overwritten by stale updates from the previous page, and a navigation to another address
/// replaces the bar when it does not have the keyboard.
#[derive(Default)]
struct AddressBar {
    synced: String,
    pending: Option<(u64, String)>,
}

impl AddressBar {
    /// Marks an address submission while the page is at `(generation, url)`.
    fn submit(&mut self, generation: u64, url: String) {
        self.pending = Some((generation, url));
    }

    fn clear_pending(&mut self) {
        self.pending = None;
    }

    /// Restores the address bar to the page's current address (e.g. on Escape).
    fn revert(&mut self, url: &str) {
        self.pending = None;
        self.synced = url.to_owned();
    }

    /// Whether the address bar should sync to `(generation, url)` given loading and focus state.
    fn should_sync(&mut self, generation: u64, url: &str, loading: bool, focused: bool) -> bool {
        if focused {
            self.pending = None;
            return false;
        }
        if let Some((from_gen, from_url)) = &self.pending {
            if (generation == *from_gen || loading) && url == from_url {
                return false;
            }
            self.pending = None;
            self.synced = url.to_owned();
            return true;
        }
        if self.synced == url {
            return false;
        }
        self.synced = url.to_owned();
        true
    }
}

/// One web pane's page.
pub(crate) struct WebPage {
    view: WebView,
    incognito: bool,
    /// Navigations count from here; raised to the engine's generation, which another host moved.
    base_generation: AtomicU64,
    /// Who has the pane, the person or an agent.
    handoff: Arc<Handoff>,
    /// A picture is ready and the window has not taken it yet; another is not announced meanwhile.
    frame_ready: Arc<AtomicBool>,
    /// What the engine was last told about the page, so a page that changes only in loading is
    /// not reported again.
    reported: Mutex<(String, String)>,
    /// Focus and pending submission state of this pane's address bar.
    address_bar: Mutex<AddressBar>,
    /// Where the page was last placed over its pane, when the system's page is a window of its own.
    placed: Mutex<Option<Placement>>,
    /// The address of the pane that the page was last sent to, or found to be at, while the pane
    /// shows a project file: a sync that sees the same address does not send the page again.
    sent: Mutex<Option<String>>,
}

/// The origin a pane that shows a project file as a page may not leave: the address the engine
/// holds for it (contract 11, section 5b). An ordinary pane has none. A project pane always has
/// one: while the engine has recorded no address yet the limit allows nothing, so that the page is
/// held before its first load as it is after it.
fn limit_of(pane: &Pane) -> Option<PageLimit> {
    pane.project_path.as_ref()?;
    Some(PageLimit::new(
        pane.url.as_deref().unwrap_or_default(),
        same_origin,
    ))
}

/// Whether the engine has served a project page again, at an address with another origin than the
/// one the page is at: it did not already send the page there. A page that has not committed yet
/// (`current` empty) is on its way to what it was sent.
fn served_again(url: &str, current: &str, sent: Option<&str>) -> bool {
    sent != Some(url) && !same_origin(url, current)
}

fn advance_base(base: &AtomicU64, nav: u64, target: u32) {
    base.fetch_max(u64::from(target).saturating_sub(nav), Ordering::AcqRel);
}

impl WebPage {
    pub(crate) fn state(&self) -> PageState {
        self.view.state()
    }

    pub(crate) fn crashed(&self) -> bool {
        self.view.crashed()
    }

    fn with_address_bar<T>(&self, f: impl FnOnce(&mut AddressBar) -> T) -> T {
        f(&mut self
            .address_bar
            .lock()
            .unwrap_or_else(PoisonError::into_inner))
    }

    pub(crate) fn submit_address(&self) {
        let (generation, url) = (Page::generation(self), self.view.state().url);
        self.with_address_bar(|bar| bar.submit(generation, url));
    }

    pub(crate) fn clear_pending_address(&self) {
        self.with_address_bar(AddressBar::clear_pending);
    }

    pub(crate) fn revert_address(&self, url: &str) {
        self.with_address_bar(|bar| bar.revert(url));
    }

    pub(crate) fn should_sync_address(&self, url: &str, loading: bool, focused: bool) -> bool {
        let generation = Page::generation(self);
        self.with_address_bar(|bar| bar.should_sync(generation, url, loading, focused))
    }

    /// The picture the page last drew, once.
    pub(crate) fn take_frame(&self) -> Option<Frame> {
        self.frame_ready.store(false, Ordering::Release);
        self.view.take_frame()
    }

    pub(crate) fn view(&self) -> &WebView {
        &self.view
    }

    /// Puts the page over its pane, when it is a window of its own. The same place is not sent
    /// twice.
    pub(crate) fn place(&self, placement: Placement) {
        let mut placed = self.placed.lock().unwrap_or_else(PoisonError::into_inner);
        if *placed == Some(placement) {
            return;
        }
        *placed = Some(placement);
        drop(placed);
        self.view.place(placement);
    }

    /// Takes the page off the screen, where it was, until it is placed again.
    pub(crate) fn hide(&self) {
        let mut placed = self.placed.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(placement) = placed.as_mut()
            && placement.visible
        {
            placement.visible = false;
            let hidden = *placement;
            drop(placed);
            self.view.place(hidden);
        }
    }

    /// Sends the page to `url` and remembers that it went there.
    fn go(&self, url: &str) {
        *self.sent.lock().unwrap_or_else(PoisonError::into_inner) = Some(url.to_owned());
        // A pane the engine already holds opens on the page it was on. An address the web view
        // refuses leaves the pane empty.
        if self.view.navigate(Navigation::Url(url)).is_err() {
            soyeht_platform::log::event("desktop.web_pane_address_refused", &[]);
        }
    }

    /// Keeps the page in step with its pane record, at every sync. A pane that shows a project
    /// file is held to the origin the engine serves it from now, and goes there when that changes.
    pub(crate) fn align(&self, pane: &Pane) {
        let nav = self.view.navigations();
        advance_base(&self.base_generation, nav, pane.generation);
        let limit = limit_of(pane);
        let limited = limit.is_some();
        self.view.limit_to_page(limit);
        let Some(url) = pane.url.as_deref().filter(|_| limited) else {
            return;
        };
        let moved = {
            let mut sent = self.sent.lock().unwrap_or_else(PoisonError::into_inner);
            let moved = served_again(url, &self.view.state().url, sent.as_deref());
            *sent = Some(url.to_owned());
            moved
        };
        if moved {
            self.go(url);
        }
    }

    pub(crate) fn control(&self) -> &Handoff {
        &self.handoff
    }

    /// The address and title that were not yet reported to the engine, and the generation to
    /// report them under, once the page has loaded something the engine can hold. The caller must
    /// call [`Self::mark_reported`] only after the engine accepts the report.
    pub(crate) fn unreported(&self) -> Option<(u64, String, String)> {
        let state = self.view.state();
        let reported = self.reported.lock().unwrap_or_else(PoisonError::into_inner);
        unreported_from(&state, Page::generation(self), &reported)
    }

    /// Commits `(url, title)` as reported to the engine after a successful send.
    pub(crate) fn mark_reported(&self, url: String, title: String) {
        *self.reported.lock().unwrap_or_else(PoisonError::into_inner) = (url, title);
    }
}

fn unreported_from(
    state: &PageState,
    generation: u64,
    reported: &(String, String),
) -> Option<(u64, String, String)> {
    let is_web = state.url.starts_with("http://") || state.url.starts_with("https://");
    if state.loading || !is_web || state.url.len() > limits::WEB_FIELD_BYTES {
        return None;
    }
    let title = &state.title[..state.title.floor_char_boundary(limits::WEB_TITLE_BYTES)];
    if reported.0 == state.url && reported.1 == title {
        return None;
    }
    Some((generation, state.url.clone(), title.to_owned()))
}

impl Page for WebPage {
    fn incognito(&self) -> bool {
        self.incognito
    }

    fn navigate(&self, target: &Target) -> Result<(), HostError> {
        let navigation = match target {
            Target::Url(url) => Navigation::Url(url),
            Target::Back => Navigation::Back,
            Target::Forward => Navigation::Forward,
            Target::Reload => Navigation::Reload,
            Target::ReloadIgnoringCache => Navigation::ReloadIgnoringCache,
        };
        let outcome = self
            .view
            .checked(navigation)
            .and_then(|navigation| self.view.navigate(navigation));
        if outcome.is_err() {
            self.clear_pending_address();
        }
        outcome.map_err(|error| match error {
            Error::OutsidePage => {
                HostError::NavigationRefused("This page does not leave its own address.")
            }
            _ => HostError::NavigationRefused("Only http and https addresses open."),
        })
    }

    fn info(&self) -> PageInfo {
        let state = self.view.state();
        PageInfo {
            url: state.url,
            title: state.title,
            loading: state.loading,
        }
    }

    fn generation(&self) -> u64 {
        self.base_generation.load(Ordering::Acquire) + self.view.navigations()
    }

    fn run_script(&self, source: &str) -> Result<String, HostError> {
        self.view
            .run_script(source)
            .map_err(|_| HostError::Internal("The page could not be read."))
    }

    fn picture(&self) -> Result<Picture, HostError> {
        let frame = self
            .view
            .capture()
            .map_err(|_| HostError::Internal("The page snapshot failed."))?;
        Ok(Picture {
            width: frame.width,
            height: frame.height,
            stride: frame.stride,
            bytes: frame.bytes,
        })
    }

    fn wheel(&self, x: f64, y: f64, lines: f64) {
        self.view.scroll(
            ScrollInput {
                x,
                y,
                dx: 0.0,
                dy: lines,
            },
            Modifiers::default(),
        );
    }

    fn handoff(&self) -> &Handoff {
        &self.handoff
    }

    fn has_cookies(&self, url: &str) -> Result<bool, HostError> {
        self.view
            .cookies_present(url)
            .map_err(|_| HostError::Internal("The page's cookies could not be read."))
    }

    fn loading_url(&self) -> Option<String> {
        self.view.state().loading_url
    }
}

/// The panes and pages under one lock so `sync` and `make` decide liveness and latest state
/// atomically.
struct RegistryState<P> {
    live: HashMap<String, Pane>,
    pages: HashMap<String, P>,
    making: HashSet<String>,
}

impl<P: Clone> RegistryState<P> {
    fn new() -> Self {
        Self {
            live: HashMap::new(),
            pages: HashMap::new(),
            making: HashSet::new(),
        }
    }

    fn sync(&mut self, panes: &[&Pane], can_make: bool) -> (Vec<(P, Pane)>, Vec<Pane>) {
        self.live = panes
            .iter()
            .map(|pane| (pane.pane_id.clone(), (*pane).clone()))
            .collect();
        self.pages.retain(|id, _| self.live.contains_key(id));
        self.making.retain(|id| self.live.contains_key(id));
        if !can_make {
            return (Vec::new(), Vec::new());
        }
        let (mut align, mut spawn) = (Vec::new(), Vec::new());
        for pane in panes {
            if let Some(page) = self.pages.get(&pane.pane_id) {
                align.push((page.clone(), (*pane).clone()));
            } else if self.making.insert(pane.pane_id.clone()) {
                spawn.push((*pane).clone());
            }
        }
        (align, spawn)
    }

    fn finish_make(&mut self, id: &str, page: P) -> Option<Pane> {
        self.making.remove(id);
        let current = self.live.get(id).cloned()?;
        if self.pages.contains_key(id) {
            return None;
        }
        self.pages.insert(id.to_owned(), page);
        Some(current)
    }
}

/// The pages of every web pane, shared by the window and the host thread.
pub(crate) struct WebRegistry {
    /// Where the profile's cookies, local storage and cache are kept.
    profile: PathBuf,
    /// The color of a page's face until it has drawn, as 0xRRGGBB.
    background: u32,
    state: Mutex<RegistryState<Arc<WebPage>>>,
    signals: async_channel::Sender<Signal>,
    /// Why there is no web view, when there is none.
    unavailable: Mutex<Option<Error>>,
}

impl WebRegistry {
    pub(crate) fn new(
        profile: PathBuf,
        background: u32,
        signals: async_channel::Sender<Signal>,
    ) -> Arc<Self> {
        Arc::new(Self {
            profile,
            background,
            state: Mutex::new(RegistryState::new()),
            signals,
            unavailable: Mutex::new(None),
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, RegistryState<Arc<WebPage>>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn get(&self, pane_id: &str) -> Option<Arc<WebPage>> {
        self.lock().pages.get(pane_id).cloned()
    }

    /// Takes every page off the screen but those of the panes the window shows now, and dismisses
    /// any open `<select>` list belonging to a pane that left the screen.
    pub(crate) fn hide_except(&self, shown: &HashSet<String>) {
        let pages: Vec<Arc<WebPage>> = self
            .lock()
            .pages
            .iter()
            .filter(|(id, _)| !shown.contains(*id))
            .map(|(_, page)| Arc::clone(page))
            .collect();
        for page in pages {
            if soyeht_webview::embedded() {
                page.hide();
            }
            if let Some(menu) = page.view().option_menu() {
                page.view().choose_option(menu.id, None);
            }
        }
    }

    /// Why the system web view is not available, once a page has failed to open.
    pub(crate) fn unavailable(&self) -> Option<Error> {
        self.unavailable
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Makes the page of every web pane that has none, and drops the pages of panes that are
    /// gone. A page is made off the interface thread: the first one loads the system library.
    pub(crate) fn sync<'a>(self: &Arc<Self>, panes: impl Iterator<Item = &'a Pane>) {
        let live: Vec<&Pane> = panes.collect();
        let can_make = self.unavailable().is_none();
        let (align, spawn) = self.lock().sync(&live, can_make);
        for (page, pane) in align {
            page.align(&pane);
        }
        for pane in spawn {
            let registry = Arc::clone(self);
            std::thread::spawn(move || registry.make(&pane));
        }
    }

    /// Drops the pages of web panes that are gone without making new ones.
    pub(crate) fn prune<'a>(&self, panes: impl Iterator<Item = &'a Pane>) {
        let live: Vec<&Pane> = panes.collect();
        self.lock().sync(&live, false);
    }

    #[cfg(test)]
    pub(crate) fn has_live(&self, pane_id: &str) -> bool {
        self.lock().live.contains_key(pane_id)
    }

    #[cfg(test)]
    pub(crate) fn is_making(&self, pane_id: &str) -> bool {
        self.lock().making.contains(pane_id)
    }

    fn make(&self, pane: &Pane) {
        let id = pane.pane_id.clone();
        let sink = self.sink(&id);
        let frame_ready = Arc::new(AtomicBool::new(false));
        let announced = Arc::clone(&frame_ready);
        let handoff = Arc::new(Handoff::default());
        let person = Arc::clone(&handoff);
        let sink: ViewSink = Arc::new(move |update| match update {
            ViewUpdate::Frame => {
                // One announcement for as many pictures as the window has not taken yet.
                if !announced.swap(true, Ordering::AcqRel) {
                    sink(update);
                }
            }
            ViewUpdate::Person => {
                // The person works in the page's own window: the pane is theirs until handed back.
                person.note(PersonInput::PageWindow);
                sink(update);
            }
            other => sink(other),
        });
        let incognito = pane.incognito == Some(true);
        let opened = Backend::get().and_then(|backend| {
            backend.open(
                &ViewOptions {
                    profile: (!incognito).then(|| self.profile.clone()),
                    scratch: Some(self.profile.join("private")),
                    background: self.background,
                    width: FIRST_SIZE.0,
                    height: FIRST_SIZE.1,
                },
                sink,
            )
        });
        match opened {
            Ok(view) => {
                let page = Arc::new(WebPage {
                    view,
                    incognito,
                    base_generation: AtomicU64::new(u64::from(pane.generation)),
                    handoff,
                    frame_ready,
                    reported: Mutex::new((String::new(), String::new())),
                    address_bar: Mutex::new(AddressBar::default()),
                    placed: Mutex::new(None),
                    sent: Mutex::new(None),
                });
                let kept = {
                    let mut state = self.lock();
                    if let Some(current) = state.finish_make(&id, Arc::clone(&page)) {
                        // Apply the latest pane state recorded while the view was opening.
                        advance_base(&page.base_generation, 0, current.generation);
                        page.view.limit_to_page(limit_of(&current));
                        if let Some(url) = &current.url {
                            page.go(url);
                        }
                        true
                    } else {
                        false
                    }
                };
                if kept {
                    self.tell(Signal::Created(id));
                }
            }
            Err(error) => {
                soyeht_platform::log::event(
                    "desktop.web_view_unavailable",
                    &[("error", error.to_string().as_str())],
                );
                // A system with no web view says so for good; a view that was only slow or
                // closed is tried again at the next sync.
                if matches!(error, Error::Unsupported | Error::Unavailable(_)) {
                    *self
                        .unavailable
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner) = Some(error);
                } else {
                    self.lock().making.remove(&id);
                }
                self.tell(Signal::Created(id));
            }
        }
    }

    /// What a page of `pane_id` reports, as a signal for the window.
    fn sink(&self, pane_id: &str) -> impl Fn(ViewUpdate) + Send + Sync + 'static {
        let (signals, pane_id) = (self.signals.clone(), pane_id.to_owned());
        move |update| {
            let signal = match update {
                ViewUpdate::Frame => Signal::Frame(pane_id.clone()),
                ViewUpdate::State | ViewUpdate::Navigating { .. } | ViewUpdate::Crashed => {
                    Signal::State(pane_id.clone())
                }
                ViewUpdate::Person => Signal::Person(pane_id.clone()),
                ViewUpdate::OptionMenu => Signal::OptionMenu(pane_id.clone()),
            };
            if signals.try_send(signal).is_err() {
                // The window is closing; nobody is left to draw.
            }
        }
    }

    fn tell(&self, signal: Signal) {
        if self.signals.try_send(signal).is_err() {
            // The window is closing; nobody is left to draw.
        }
    }
}

impl Pages for WebRegistry {
    fn page(&self, pane_id: &str) -> Option<Arc<dyn Page>> {
        self.get(pane_id).map(|page| page as Arc<dyn Page>)
    }
}

#[cfg(test)]
mod report_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    /// The cases of `contracts/vectors/project-page-origin.json`, which every client passes.
    const VECTOR: &str = include_str!("../../../../../contracts/vectors/project-page-origin.json");

    fn pane(url: Option<&str>, project_path: Option<&str>) -> Pane {
        let mut pane = json!({
            "paneId": "p1", "workspaceId": "w", "name": "p1", "cwd": "/work", "mode": "web",
            "state": "idle", "source": "none", "confidence": 0.0, "phrase": "", "generation": 1,
            "cols": 80, "rows": 24, "record": false
        });
        pane["url"] = json!(url);
        pane["projectPath"] = json!(project_path);
        serde_json::from_value(pane).unwrap()
    }

    /// What a page the engine serves may do, case by case: the top level goes where the rule says,
    /// and a frame also where the page made the address itself.
    #[test]
    fn a_limited_view_follows_the_shared_vector_for_the_page_and_its_frames() {
        let vector: Value = serde_json::from_str(VECTOR).unwrap();
        let cases = vector["cases"].as_array().unwrap();
        assert!(cases.len() > 20);
        for case in cases {
            let (page, target) = (
                case["page"].as_str().unwrap(),
                case["target"].as_str().unwrap(),
            );
            let same = case["same"].as_bool().unwrap();
            let limit = PageLimit::new(page, same_origin);
            assert_eq!(limit.allows(target), same, "{}", case["name"]);
            // A frame also holds what the page made, which the vector says is not the same origin.
            let made = ["about:blank", "about:srcdoc", "data:", "blob:"]
                .iter()
                .any(|scheme| target.to_ascii_lowercase().starts_with(scheme))
                && target.len() > "data:".len();
            let made = made || target == "about:blank";
            assert_eq!(limit.allows_frame(target), same || made, "{}", case["name"]);
        }
    }

    #[test]
    fn only_a_pane_that_shows_a_project_file_is_limited_and_with_no_address_to_nothing() {
        let url = "http://127.0.0.1:5000/0123/index.html";
        let limit = limit_of(&pane(Some(url), Some("site/index.html"))).unwrap();
        assert!(limit.allows("http://127.0.0.1:5000/0123/other.html"));
        assert!(!limit.allows("http://127.0.0.1:5001/0123/index.html"));
        assert!(limit.allows_frame("about:blank") && limit.allows_frame("data:text/html,x"));
        // An ordinary pane has no limit, with an address or without.
        assert!(limit_of(&pane(Some(url), None)).is_none());
        assert!(limit_of(&pane(None, None)).is_none());
        // A project pane the engine has not given an address yet is limited, and to nothing: not
        // the address it will have, not a frame the page makes.
        let none_yet = limit_of(&pane(None, Some("site/index.html"))).unwrap();
        for uri in [
            url,
            "http://127.0.0.1:5000/",
            "https://example.com/",
            "about:blank",
            "about:srcdoc",
            "data:text/html,x",
            "blob:http://127.0.0.1:5000/7a1c",
        ] {
            assert!(!none_yet.allows(uri), "{uri}");
            assert!(!none_yet.allows_frame(uri), "{uri}");
        }
    }

    #[test]
    fn a_page_is_sent_again_only_when_the_engine_served_it_at_another_origin() {
        let served = "http://127.0.0.1:5000/0123/index.html";
        let again = "http://127.0.0.1:6000/4567/index.html";
        // The first load has not committed yet: the page is on its way to what it was sent.
        assert!(!served_again(served, "", Some(served)));
        assert!(!served_again(served, "about:blank", Some(served)));
        // The page is where the engine says, or elsewhere in the same origin.
        assert!(!served_again(
            served,
            "http://127.0.0.1:5000/0123/other.html",
            None
        ));
        // The engine restarted and served the file at a new port and token.
        assert!(served_again(
            again,
            "http://127.0.0.1:5000/0123/other.html",
            Some(served)
        ));
        assert!(served_again(again, "", Some(served)));
        // It was sent there already: not again, whatever the page shows meanwhile.
        assert!(!served_again(
            again,
            "http://127.0.0.1:5000/0123/index.html",
            Some(again)
        ));
        // A project pane whose address the engine records later, while the page shows nothing yet,
        // is sent there.
        assert!(served_again(served, "", None));
        assert!(served_again(served, "about:blank", None));
        // A pane that was not limited before and shows another origin is sent to its address.
        assert!(served_again(served, "https://example.com/", None));
    }

    #[test]
    fn address_bar_keeps_draft_across_blur_until_navigation_or_revert() {
        let mut bar = AddressBar::default();
        // Initial load syncs the address.
        assert!(bar.should_sync(1, "https://a.test/", false, false));
        // While focused, incoming addresses do not overwrite the draft.
        assert!(!bar.should_sync(1, "https://a.test/", false, true));
        assert!(!bar.should_sync(2, "https://b.test/", false, true));
        // After blur without navigation, the draft stays even if state ticks again.
        assert!(!bar.should_sync(1, "https://a.test/", false, false));
        // Navigating to another address while unfocused replaces the draft.
        assert!(bar.should_sync(2, "https://b.test/", false, false));
        assert!(!bar.should_sync(2, "https://b.test/", false, false));
        // Submitting ignores stale updates and in-flight loads still on the old URL.
        bar.submit(2, "https://b.test/".into());
        assert!(!bar.should_sync(2, "https://b.test/", false, false));
        assert!(!bar.should_sync(3, "https://b.test/", true, false));
        assert!(bar.should_sync(3, "https://new.test/", true, false));
        // Reverting (Escape) restores sync to the current page so future updates stay quiet.
        bar.revert("https://new.test/");
        assert!(!bar.should_sync(3, "https://new.test/", false, false));
    }

    #[test]
    fn unreported_stays_pending_until_marked_reported() {
        let state = PageState {
            url: "https://example.com/".into(),
            title: "Example".into(),
            loading: false,
            ..PageState::default()
        };
        let mut reported = (String::new(), String::new());
        // Asked twice: reading what is owed does not mark it as told.
        for _ in 0..2 {
            assert_eq!(
                unreported_from(&state, 3, &reported),
                Some((3, "https://example.com/".into(), "Example".into()))
            );
        }
        reported = (state.url.clone(), state.title.clone());
        assert_eq!(unreported_from(&state, 3, &reported), None);
    }

    #[test]
    fn a_person_update_signals_focus_separately_from_page_state() {
        let (tx, rx) = async_channel::unbounded();
        let registry = WebRegistry::new(PathBuf::from("profile"), 0, tx);
        let sink = registry.sink("p1");
        sink(ViewUpdate::State);
        sink(ViewUpdate::Person);
        sink(ViewUpdate::Crashed);
        sink(ViewUpdate::OptionMenu);
        assert_eq!(rx.try_recv().unwrap(), Signal::State("p1".into()));
        assert_eq!(rx.try_recv().unwrap(), Signal::Person("p1".into()));
        assert_eq!(rx.try_recv().unwrap(), Signal::State("p1".into()));
        assert_eq!(rx.try_recv().unwrap(), Signal::OptionMenu("p1".into()));
    }

    #[test]
    fn closed_or_updated_pane_while_making_leaves_no_orphan_and_uses_latest_url() {
        let mut state = RegistryState::<u32>::new();
        let initial = pane(None, Some("site/index.html"));
        let begin = |state: &mut RegistryState<u32>| state.sync(&[&initial], true).1.len();
        assert_eq!(begin(&mut state), 1);
        state.sync(&[], true);
        assert!(state.finish_make("p1", 1).is_none() && state.pages.is_empty());

        assert_eq!(begin(&mut state), 1);
        let url = "http://127.0.0.1:5000/0123/index.html";
        let updated = pane(Some(url), Some("site/index.html"));
        let (align, spawn) = state.sync(&[&updated], true);
        assert!(align.is_empty() && spawn.is_empty());
        let latest = state.finish_make("p1", 2).unwrap();
        assert_eq!(latest.url.as_deref(), Some(url));
        assert_eq!(state.pages.get("p1"), Some(&2));
    }
}
