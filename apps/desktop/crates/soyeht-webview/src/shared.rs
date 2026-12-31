//! What every back end does the same way: what a view shares with the threads that hold it, the
//! waits for an answer that comes later, and the start of the thread that serves the views.

use crate::{
    Error, Frame, Navigation, OptionMenu, PageState, Placement, Result, ViewOptions, ViewSink,
    ViewUpdate,
    policy::{self, PageLimit},
};
use std::sync::{
    Arc, Mutex, PoisonError,
    atomic::{AtomicBool, AtomicU64, Ordering},
    mpsc,
};
use std::time::Duration;

/// How long the first view waits for the thread that serves the views to start, and a view for
/// its page.
pub(crate) const START_TIMEOUT: Duration = Duration::from_secs(30);
/// How long a script waits for an answer.
pub(crate) const SCRIPT_TIMEOUT: Duration = Duration::from_secs(20);
/// How long a capture of the page waits for an answer.
pub(crate) const CAPTURE_TIMEOUT: Duration = Duration::from_secs(45);

struct PendingOptionMenu {
    menu: OptionMenu,
    respond: Box<dyn FnOnce(Option<u32>) + Send>,
}

/// What the other threads see of a view.
pub(crate) struct Shared {
    /// The latest picture, where the page is drawn off screen; it stays empty where the page is a
    /// window of its own.
    frame: Mutex<Option<Frame>>,
    state: Mutex<PageState>,
    navigations: AtomicU64,
    crashed: AtomicBool,
    option_menu: Mutex<Option<PendingOptionMenu>>,
    /// The origin the view may not leave, when it shows a page the engine serves.
    limit: Mutex<Option<PageLimit>>,
    sink: ViewSink,
}

impl Shared {
    pub fn new(sink: ViewSink) -> Self {
        Self {
            frame: Mutex::new(None),
            state: Mutex::new(PageState::default()),
            navigations: AtomicU64::new(0),
            crashed: AtomicBool::new(false),
            option_menu: Mutex::new(None),
            limit: Mutex::new(None),
            sink,
        }
    }

    /// Keeps the origin the view may not leave, or lifts it.
    pub fn set_limit(&self, limit: Option<PageLimit>) {
        *self.limit.lock().unwrap_or_else(PoisonError::into_inner) = limit;
    }

    pub fn limit(&self) -> Option<PageLimit> {
        self.limit
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Refuses an address the view's limit does not allow, before it is sent to the page. Back,
    /// forward and reload stay allowed.
    pub fn checked<'a>(&self, navigation: Navigation<'a>) -> Result<Navigation<'a>> {
        match (&navigation, self.limit()) {
            (Navigation::Url(url), Some(limit)) if !limit.allows(url) => Err(Error::OutsidePage),
            _ => Ok(navigation),
        }
    }

    pub fn tell(&self, update: ViewUpdate) {
        (self.sink)(update);
    }

    /// The latest picture, once; `None` when the page has drawn nothing since.
    pub fn take_frame(&self) -> Option<Frame> {
        self.frame
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    /// Keeps a picture the page drew and tells the window.
    #[cfg(target_os = "linux")]
    pub fn put_frame(&self, frame: Frame) {
        *self.frame.lock().unwrap_or_else(PoisonError::into_inner) = Some(frame);
        self.tell(ViewUpdate::Frame);
    }

    pub fn state(&self) -> PageState {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Keeps `state` and tells the window, when it is not what the window already has.
    /// A crashed page keeps its crashed state until a new navigation begins.
    pub fn set_state(&self, state: PageState) {
        if self.crashed() {
            return;
        }
        let mut current = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if *current != state {
            *current = state;
            drop(current);
            self.tell(ViewUpdate::State);
        }
    }

    /// The view was sent to an address, which its own thread has not started on yet: whoever asks
    /// meanwhile hears where the page goes.
    pub fn sent_to(&self, navigation: Navigation<'_>) {
        if let Navigation::Url(url) = navigation {
            let mut current = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            current.loading_url = Some(url.to_owned());
        }
    }

    /// How many navigations the view has begun.
    pub fn navigations(&self) -> u64 {
        self.navigations.load(Ordering::Relaxed)
    }

    /// A navigation began: counts it, clears any prior crash state, and tells the window.
    pub fn navigation_began(&self) {
        self.crashed.store(false, Ordering::Release);
        let count = self.navigations.fetch_add(1, Ordering::Relaxed) + 1;
        self.tell(ViewUpdate::Navigating { count });
    }

    /// Whether the web process of the page ended unexpectedly.
    pub fn crashed(&self) -> bool {
        self.crashed.load(Ordering::Acquire)
    }

    /// Marks the page's web process as terminated, keeping the address and title so Reload stays
    /// usable while clearing loading and history flags, and tells the window.
    pub fn mark_crashed(&self) {
        self.crashed.store(true, Ordering::Release);
        let mut current = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        *current = crashed_state(&current);
        drop(current);
        self.tell(ViewUpdate::Crashed);
    }

    /// Clears the crash notice after a blank view is rebuilt with nothing to load, and tells the
    /// window so it draws the blank state again.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn clear_crashed(&self) {
        if self.crashed.swap(false, Ordering::AcqRel) {
            self.tell(ViewUpdate::State);
        }
    }

    /// The `<select>` list the page is asking to show, if any.
    pub fn option_menu(&self) -> Option<OptionMenu> {
        self.option_menu
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map(|pending| pending.menu.clone())
    }

    /// Presents a `<select>` list to the window, dismissing any previous one.
    #[cfg(any(target_os = "linux", test))]
    pub fn set_option_menu(
        &self,
        menu: OptionMenu,
        respond: impl FnOnce(Option<u32>) + Send + 'static,
    ) {
        let previous = self
            .option_menu
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .replace(PendingOptionMenu {
                menu,
                respond: Box::new(respond),
            });
        if let Some(previous) = previous {
            (previous.respond)(None);
        }
        self.tell(ViewUpdate::OptionMenu);
    }

    /// Dismisses any open `<select>` list and tells the window if one was open.
    #[cfg(any(target_os = "linux", test))]
    pub fn clear_option_menu(&self) {
        let previous = self
            .option_menu
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(previous) = previous {
            (previous.respond)(None);
            self.tell(ViewUpdate::OptionMenu);
        }
    }

    /// Answers the open `<select>` list matching `id` with the chosen item, or `None` to close it.
    pub fn choose_option(&self, id: u64, index: Option<u32>) {
        let pending = {
            let mut slot = self
                .option_menu
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if slot.as_ref().is_some_and(|pending| pending.menu.id == id) {
                slot.take()
            } else {
                None
            }
        };
        if let Some(pending) = pending {
            (pending.respond)(index);
            self.tell(ViewUpdate::OptionMenu);
        }
    }
}

/// The next number of a view and what it shares, for a view `sink` hears of.
pub(crate) fn new_view(counter: &AtomicU64, sink: ViewSink) -> (u64, Arc<Shared>) {
    (
        counter.fetch_add(1, Ordering::Relaxed),
        Arc::new(Shared::new(sink)),
    )
}

/// Does `work` on the view that was looked up, or answers that there is none any more.
pub(crate) fn ask_found<Table, View, T>(
    table: &Table,
    found: Option<View>,
    reply: mpsc::Sender<Result<T>>,
    work: impl FnOnce(&Table, &View, mpsc::Sender<Result<T>>),
) {
    match found {
        Some(view) => work(table, &view, reply),
        None => reply_with(&reply, Err(Error::Closed)),
    }
}

/// The calls of a view that read what it shares: the facade of each back end has them as they are.
macro_rules! shared_view_calls {
    () => {
        /// The latest picture the page drew, once; `None` when it has drawn nothing since.
        pub fn take_frame(&self) -> Option<$crate::Frame> {
            self.shared.take_frame()
        }

        pub fn state(&self) -> $crate::PageState {
            self.shared.state()
        }

        /// Limits the view to the origin of a page the engine serves (or lifts the limit): it
        /// goes nowhere else, whoever asks.
        pub fn limit_to_page(&self, limit: Option<$crate::PageLimit>) {
            self.shared.set_limit(limit);
        }

        /// The navigation, if the view's limit lets it happen: the window asks before it
        /// navigates, so a refusal can be answered at once (`Error::OutsidePage`).
        pub fn checked<'a>(
            &self,
            navigation: $crate::Navigation<'a>,
        ) -> $crate::Result<$crate::Navigation<'a>> {
            self.shared.checked(navigation)
        }

        /// How many navigations the view has begun.
        pub fn navigations(&self) -> u64 {
            self.shared.navigations()
        }

        /// Whether the web process of the page ended unexpectedly.
        pub fn crashed(&self) -> bool {
            self.shared.crashed()
        }

        /// The `<select>` list the page is asking to show, if any.
        pub fn option_menu(&self) -> Option<$crate::OptionMenu> {
            self.shared.option_menu()
        }

        /// Answers the page's `<select>` list with the chosen item, or `None` to close it.
        pub fn choose_option(&self, id: u64, index: Option<u32>) {
            self.shared.choose_option(id, index);
        }
    };
}
pub(crate) use shared_view_calls;

/// An answer to a request that the thread of the views makes, or does not.
pub(crate) fn reply_with<T>(reply: &mpsc::Sender<Result<T>>, value: Result<T>) {
    if reply.send(value).is_err() {
        // The caller timed out and left; there is nobody to tell.
    }
}

/// Waits for what the thread of the views sends back.
pub(crate) fn await_answer<T>(answer: &mpsc::Receiver<Result<T>>, timeout: Duration) -> Result<T> {
    answer.recv_timeout(timeout).map_err(|error| match error {
        mpsc::RecvTimeoutError::Timeout => Error::Timeout,
        mpsc::RecvTimeoutError::Disconnected => Error::Closed,
    })?
}

/// Caches a started backend or a permanent unavailability error, while letting transient errors
/// such as [`Error::Timeout`] be retried on the next call.
pub(crate) fn cached_backend<B: 'static>(
    slot: &Mutex<Option<Result<&'static B>>>,
    start: impl FnOnce() -> Result<B>,
) -> Result<&'static B> {
    let mut kept = slot.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(answer) = kept.as_ref() {
        return answer.clone();
    }
    let answer = match start() {
        Ok(backend) => Ok(&*Box::leak(Box::new(backend))),
        Err(error) if matches!(error, Error::Unavailable(_) | Error::Unsupported) => Err(error),
        Err(error) => return Err(error),
    };
    *kept = Some(answer.clone());
    answer
}

/// What the start of the views' thread says, kept while it has not said it.
pub(crate) type Starting<T> = Mutex<Option<mpsc::Receiver<Result<T>>>>;

/// Starts the thread of the views and waits until it says it can take them. A caller whose wait
/// ran out and asks again waits for the same start and does not make a second thread.
pub(crate) fn start_thread<T: Send + 'static>(
    starting: &Starting<T>,
    timeout: Duration,
    serve: impl FnOnce(&mpsc::Sender<Result<T>>) + Send + 'static,
) -> Result<T> {
    let mut starting = starting.lock().unwrap_or_else(PoisonError::into_inner);
    let started = if let Some(started) = starting.take() {
        started
    } else {
        let (ready, started) = mpsc::channel();
        std::thread::Builder::new()
            .name("soyeht-webview".into())
            .spawn(move || serve(&ready))
            .map_err(|_| Error::Unavailable("the web view thread did not start"))?;
        started
    };
    match started.recv_timeout(timeout) {
        Ok(result) => result,
        Err(mpsc::RecvTimeoutError::Timeout) => {
            *starting = Some(started);
            Err(Error::Timeout)
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => Err(Error::Closed),
    }
}

/// The web view can be given a debugging server or switches from the environment of the process.
/// A web pane never runs with one: it would be a way into the page.
pub(crate) fn refuse_environment(names: &[&str], why: &'static str) -> Result<()> {
    if names.iter().any(|name| std::env::var_os(name).is_some()) {
        return Err(Error::Unavailable(why));
    }
    Ok(())
}

/// What a navigation loads, with the address in the form the web view takes.
#[derive(Clone)]
pub(crate) enum Target<Address> {
    Url(Address),
    Back,
    Forward,
    Reload,
    ReloadIgnoringCache,
}

impl<Address> Target<Address> {
    /// `address` makes the web view's form of an address, which cannot hold every text.
    pub fn new(
        navigation: Navigation<'_>,
        address: impl FnOnce(&str) -> Option<Address>,
    ) -> Result<Self> {
        Ok(match navigation {
            Navigation::Url(url) => {
                if !policy::allows_request(url) {
                    return Err(Error::Page("only http and https addresses open"));
                }
                Self::Url(address(url).ok_or(Error::Page("the address is not text"))?)
            }
            Navigation::Back => Self::Back,
            Navigation::Forward => Self::Forward,
            Navigation::Reload => Self::Reload,
            Navigation::ReloadIgnoringCache => Self::ReloadIgnoringCache,
        })
    }
}

/// The page's state after its process exited: keeps the address and title so the address bar and
/// reload button stay usable while clearing loading and history flags.
fn crashed_state(previous: &PageState) -> PageState {
    PageState {
        url: previous.url.clone(),
        loading_url: None,
        title: previous.title.clone(),
        loading: false,
        progress: 1.0,
        can_go_back: false,
        can_go_forward: false,
    }
}

/// What a retired view navigates to once recreated: the requested address, or the last web
/// address it held when asked to reload or step through history (which died with the process).
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn recovery_target<Address: Clone>(
    target: &Target<Address>,
    last_url: &str,
    address: impl FnOnce(&str) -> Option<Address>,
) -> Option<Target<Address>> {
    match target {
        Target::Url(url) => Some(Target::Url(url.clone())),
        Target::Back | Target::Forward | Target::Reload | Target::ReloadIgnoringCache => {
            // ignored: an address that cannot be opened again leaves nothing to recover.
            Target::new(Navigation::Url(last_url), address).ok()
        }
    }
}

/// A view whose browser process exited and whose controller was disposed, kept so the next
/// navigation or reload recreates it while retaining concurrent navigation, placement, size, and
/// focus requests.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) struct DeadView<Address> {
    pub options: ViewOptions,
    pub shared: Arc<Shared>,
    pub placement: Option<Placement>,
    pub last_url: String,
    pub focused: bool,
    pub pending_target: Option<Target<Address>>,
    pub recreating: bool,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl<Address> DeadView<Address> {
    /// Records the latest navigation target; returns `true` when this call should start building
    /// the replacement view and `false` when a recreation is already in flight.
    pub fn begin_navigate(&mut self, target: Target<Address>) -> bool {
        self.pending_target = Some(target);
        if self.recreating {
            return false;
        }
        self.recreating = true;
        true
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        self.options.width = width;
        self.options.height = height;
    }

    pub fn place(&mut self, placement: Placement) {
        self.placement = Some(placement);
    }

    pub fn set_focus(&mut self, focused: bool) {
        self.focused = focused;
    }

    pub fn build_failed(&mut self) {
        self.recreating = false;
        self.pending_target = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// What a view shares, and every update it told.
    fn heard() -> (Shared, Arc<Mutex<Vec<ViewUpdate>>>) {
        let heard = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&heard);
        let shared = Shared::new(Arc::new(move |update| sink.lock().unwrap().push(update)));
        (shared, heard)
    }

    #[test]
    fn a_state_that_changed_is_told_once_and_a_navigation_is_counted() {
        let (shared, heard) = heard();
        let state = PageState {
            url: "https://example.com/".into(),
            ..PageState::default()
        };
        shared.set_state(state.clone());
        shared.set_state(state.clone());
        shared.navigation_began();
        assert_eq!(shared.state(), state);
        assert_eq!(shared.navigations(), 1);
        assert_eq!(
            *heard.lock().unwrap(),
            [ViewUpdate::State, ViewUpdate::Navigating { count: 1 }]
        );
    }

    #[test]
    fn an_address_that_is_not_a_web_address_or_not_text_is_refused() {
        let text = |url: &str| Some(url.to_owned());
        assert!(Target::new(Navigation::Url("https://example.com/"), text).is_ok());
        assert!(Target::new(Navigation::Url("file:///etc/passwd"), text).is_err());
        assert!(Target::new(Navigation::Url("https://a.b/"), |_| None::<String>).is_err());
        assert!(matches!(
            Target::<String>::new(Navigation::Back, text),
            Ok(Target::Back)
        ));
    }

    #[test]
    fn a_limited_view_refuses_an_address_of_another_origin_and_keeps_back_and_reload() {
        fn same_scheme(page: &str, target: &str) -> bool {
            page.split(':').next() == target.split(':').next()
        }
        let shared = Shared::new(Arc::new(|_| {}));
        let elsewhere = Navigation::Url("ftp://example.com/");
        assert!(shared.checked(elsewhere).is_ok());
        shared.set_limit(Some(PageLimit::new("https://a/", same_scheme)));
        assert!(shared.checked(elsewhere).is_err());
        for fine in [
            Navigation::Url("https://b/"),
            Navigation::Back,
            Navigation::Forward,
            Navigation::Reload,
            Navigation::ReloadIgnoringCache,
        ] {
            assert!(shared.checked(fine).is_ok());
        }
        shared.set_limit(None);
        assert!(shared.checked(elsewhere).is_ok());
    }

    #[test]
    fn web_crash_is_reported_and_cleared_when_a_new_navigation_begins() {
        let (shared, heard) = heard();
        assert!(!shared.crashed());
        shared.mark_crashed();
        assert!(shared.crashed());
        shared.navigation_began();
        assert!(!shared.crashed());
        shared.mark_crashed();
        shared.clear_crashed();
        shared.clear_crashed();
        assert!(!shared.crashed());
        assert_eq!(
            *heard.lock().unwrap(),
            [
                ViewUpdate::Crashed,
                ViewUpdate::Navigating { count: 1 },
                ViewUpdate::Crashed,
                ViewUpdate::State,
            ]
        );
    }

    #[test]
    fn web_option_menu_delivers_its_choice_once_and_ignores_stale_ids() {
        let shared = Shared::new(Arc::new(|_| {}));
        let chosen = Arc::new(Mutex::new(Vec::new()));
        let first = Arc::clone(&chosen);
        let menu = |id| OptionMenu {
            id,
            rect: crate::Rect::default(),
            items: vec![],
        };
        shared.set_option_menu(menu(1), move |pick| first.lock().unwrap().push((1, pick)));
        assert_eq!(shared.option_menu().map(|m| m.id), Some(1));
        // A stale id does nothing.
        shared.choose_option(99, Some(0));
        assert_eq!(shared.option_menu().map(|m| m.id), Some(1));
        // Opening a second menu dismisses the first.
        let second = Arc::clone(&chosen);
        shared.set_option_menu(menu(2), move |pick| second.lock().unwrap().push((2, pick)));
        shared.choose_option(2, Some(3));
        assert!(shared.option_menu().is_none());
        // Clearing an open menu dismisses it with None.
        let third = Arc::clone(&chosen);
        shared.set_option_menu(menu(3), move |pick| third.lock().unwrap().push((3, pick)));
        shared.clear_option_menu();
        assert!(shared.option_menu().is_none());
        assert_eq!(
            *chosen.lock().unwrap(),
            [(1, None), (2, Some(3)), (3, None)]
        );
    }

    #[test]
    fn an_answer_that_never_comes_is_a_timeout_and_a_gone_thread_is_closed() {
        let (reply, answer) = mpsc::channel::<Result<u8>>();
        assert_eq!(
            await_answer(&answer, Duration::from_millis(5)),
            Err(Error::Timeout)
        );
        reply_with(&reply, Ok(3));
        assert_eq!(await_answer(&answer, Duration::from_millis(5)), Ok(3));
        drop(reply);
        assert_eq!(
            await_answer(&answer, Duration::from_millis(5)),
            Err(Error::Closed)
        );
    }

    #[test]
    fn a_crashed_web_state_keeps_the_address_for_reload_and_recovery_uses_it() {
        let before = PageState {
            url: "https://example.com/page".into(),
            loading_url: Some("https://next.example/".into()),
            title: "Example".into(),
            loading: true,
            progress: 0.5,
            can_go_back: true,
            can_go_forward: true,
        };
        assert_eq!(
            crashed_state(&before),
            PageState {
                url: "https://example.com/page".into(),
                loading_url: None,
                title: "Example".into(),
                loading: false,
                progress: 1.0,
                can_go_back: false,
                can_go_forward: false,
            }
        );

        let text = |url: &str| Some(url.to_owned());
        let reload = recovery_target(&Target::<String>::Reload, &before.url, text);
        assert!(matches!(reload, Some(Target::Url(u)) if u == before.url));
        let fresh = recovery_target(
            &Target::Url("https://other.example/".to_owned()),
            &before.url,
            text,
        );
        assert!(matches!(fresh, Some(Target::Url(u)) if u == "https://other.example/"));
        assert!(recovery_target(&Target::<String>::Reload, "", text).is_none());
        assert!(recovery_target(&Target::<String>::Back, "about:blank", text).is_none());
    }

    #[test]
    fn a_crashed_web_state_is_not_overwritten_until_a_navigation_begins() {
        let shared = Shared::new(Arc::new(|_| {}));
        shared.set_state(PageState {
            url: "https://example.com/".into(),
            title: "Example".into(),
            loading: true,
            can_go_back: true,
            ..PageState::default()
        });
        shared.mark_crashed();
        // A late pre-crash or dying-handler refresh must not overwrite the crashed state.
        shared.set_state(PageState {
            url: String::new(),
            loading_url: Some("https://stale.example/".into()),
            title: String::new(),
            loading: true,
            progress: 0.5,
            can_go_back: true,
            can_go_forward: false,
        });
        assert_eq!(
            shared.state(),
            PageState {
                url: "https://example.com/".into(),
                loading_url: None,
                title: "Example".into(),
                loading: false,
                progress: 1.0,
                can_go_back: false,
                can_go_forward: false,
            }
        );
        // Once a new navigation begins, state updates apply normally again.
        shared.navigation_began();
        shared.set_state(PageState {
            url: "https://other.example/".into(),
            ..PageState::default()
        });
        assert_eq!(shared.state().url, "https://other.example/");
    }

    #[test]
    fn dead_web_view_keeps_concurrent_navigation_placement_size_and_focus_while_recreating() {
        let shared = Arc::new(Shared::new(Arc::new(|_| {})));
        let mut dead = DeadView {
            options: ViewOptions {
                profile: None,
                scratch: None,
                background: 0,
                width: 800,
                height: 600,
            },
            shared,
            placement: None,
            last_url: "https://before.example/".into(),
            focused: false,
            pending_target: None,
            recreating: false,
        };
        assert!(dead.begin_navigate(Target::Reload));
        // While recreating, a second navigation, resize, placement, and focus are all kept.
        assert!(!dead.begin_navigate(Target::Url("https://next.example/".to_owned())));
        dead.resize(1200, 900);
        let placed = Placement {
            window: crate::WindowHandle(1),
            page: crate::Rect {
                x: 10.0,
                y: 20.0,
                width: 1200.0,
                height: 900.0,
            },
            clip: crate::Rect::default(),
            scale: 1.0,
            visible: true,
        };
        dead.place(placed);
        dead.set_focus(true);
        assert_eq!(dead.options.width, 1200);
        assert_eq!(dead.options.height, 900);
        assert_eq!(dead.placement, Some(placed));
        assert!(dead.focused);
        assert!(matches!(
            dead.pending_target,
            Some(Target::Url(ref url)) if url == "https://next.example/"
        ));
        dead.build_failed();
        assert!(!dead.recreating);
        assert!(dead.pending_target.is_none());
    }

    #[test]
    fn backend_cache_retries_timeout_and_keeps_permanent_results() {
        let slot = Mutex::new(None);
        let mut calls = 0_u32;
        let first = cached_backend(&slot, || {
            calls += 1;
            Err::<u32, _>(Error::Timeout)
        });
        assert_eq!(first, Err(Error::Timeout));
        let second = cached_backend(&slot, || {
            calls += 1;
            Ok(7_u32)
        });
        assert_eq!(second, Ok(&7));
        let third = cached_backend(&slot, || {
            calls += 1;
            Ok(9_u32)
        });
        assert_eq!(third, Ok(&7));
        assert_eq!(calls, 2);

        let permanent = Mutex::new(None);
        let mut perm_calls = 0_u32;
        for _ in 0..2 {
            assert_eq!(
                cached_backend(&permanent, || {
                    perm_calls += 1;
                    Err::<u32, _>(Error::Unavailable("missing"))
                }),
                Err(Error::Unavailable("missing"))
            );
        }
        assert_eq!(perm_calls, 1);
    }

    #[test]
    fn a_start_that_took_too_long_is_waited_for_again_and_not_repeated() {
        let starting: Starting<u32> = Mutex::new(None);
        let (go, gate) = mpsc::channel::<()>();
        let slow = start_thread(&starting, Duration::ZERO, move |ready| {
            gate.recv().unwrap();
            ready.send(Ok(1)).unwrap();
        });
        assert_eq!(slow, Err(Error::Timeout));
        go.send(()).unwrap();
        let again = start_thread(&starting, Duration::from_secs(60), |_| {
            panic!("a second thread")
        });
        assert_eq!(again, Ok(1));
    }
}
