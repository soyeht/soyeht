//! The WebKitGTK 4.1 back end. GTK is not thread safe and wants a main loop, so one thread of its
//! own owns every GTK object and runs that loop; the rest of the program talks to it through
//! jobs and gets pictures, state and answers back. Nothing here draws on the screen: the page is
//! rendered into an off-screen window and read out as pixels.

mod calls;
mod ffi;
mod input;
mod view;

use crate::{
    Error, Frame, KeyInput, Modifiers, Navigation, Placement, Pointer, Result, ScrollInput,
    ViewOptions, ViewSink,
    shared::{
        CAPTURE_TIMEOUT, SCRIPT_TIMEOUT, START_TIMEOUT, Shared, Starting, ask_found, await_answer,
        cached_backend, new_view, refuse_environment, reply_with, shared_view_calls, start_thread,
    },
};
use ffi::{Api, Ptr};
use std::{
    cell::RefCell,
    collections::HashMap,
    ffi::{CStr, c_int, c_uint},
    path::PathBuf,
    rc::Rc,
    sync::{Arc, Mutex, atomic::AtomicU64, mpsc},
    time::Duration,
};
use view::ViewCtx;

type Job = Box<dyn FnOnce(&Gtk) + Send>;

/// What the GTK thread holds. Only that thread touches it.
pub(crate) struct Gtk {
    api: &'static Api,
    /// One persistent context for each profile directory, shared by its views.
    contexts: RefCell<HashMap<PathBuf, Ptr>>,
    views: RefCell<HashMap<u64, Rc<ViewCtx>>>,
}

impl Gtk {
    fn on_wayland(&self) -> bool {
        // SAFETY: GTK is initialized on this thread; the name is a constant of the type system.
        unsafe {
            let display = (self.api.gdk_display_get_default)();
            !display.is_null()
                && CStr::from_ptr((self.api.g_type_name_from_instance)(display))
                    == c"GdkWaylandDisplay"
        }
    }
}

thread_local! {
    static GTK: RefCell<Option<Rc<Gtk>>> = const { RefCell::new(None) };
}

/// The process's web view service: the thread that runs GTK.
pub struct Backend {
    api: &'static Api,
    next_view: AtomicU64,
}

static BACKEND: Mutex<Option<Result<&'static Backend>>> = Mutex::new(None);
static STARTING: Starting<&'static Api> = Mutex::new(None);

impl Backend {
    /// The service, started on first use. A machine without the system web view, or without a
    /// display, gets the same error on every call. A start that only ran out of time is not kept,
    /// and the same start is waited for again.
    pub fn get() -> Result<&'static Self> {
        cached_backend(&BACKEND, Self::start)
    }

    fn start() -> Result<Self> {
        // A site's inspector can be opened from the environment of the process (an inspector
        // server that listens on a port).
        refuse_environment(
            &[
                concat!("WEBKIT", "_INSPECTOR_SERVER"),
                concat!("WEBKIT", "_INSPECTOR_HTTP_SERVER"),
            ],
            "the environment turns on a debugging server of the web view",
        )?;
        let api = start_thread(&STARTING, START_TIMEOUT, serve)?;
        Ok(Self {
            api,
            next_view: AtomicU64::new(1),
        })
    }

    /// Runs `job` on the GTK thread, after what was posted before it.
    fn post(&self, job: Job) {
        post_job(self.api, job);
    }

    /// Runs `job` on the GTK thread and waits for what it sends back.
    fn ask<T: Send + 'static>(
        &self,
        timeout: Duration,
        job: impl FnOnce(&Gtk, mpsc::Sender<Result<T>>) + Send + 'static,
    ) -> Result<T> {
        let (reply, answer) = mpsc::channel();
        self.post(Box::new(move |gtk| job(gtk, reply)));
        await_answer(&answer, timeout)
    }

    /// Opens a view. `sink` hears of pictures, state and navigations from the GTK thread.
    pub fn open(&'static self, options: &ViewOptions, sink: ViewSink) -> Result<WebView> {
        let (id, shared) = new_view(&self.next_view, sink);
        let options = options.clone();
        let for_view = Arc::clone(&shared);
        self.ask(START_TIMEOUT, move |gtk, reply| {
            match view::create(gtk, id, &options, for_view) {
                Ok(()) => {
                    if reply.send(Ok(())).is_err() {
                        view::destroy(gtk, id);
                    }
                }
                Err(error) => reply_with(&reply, Err(error)),
            }
        })?;
        Ok(WebView {
            id,
            backend: self,
            shared,
        })
    }
}

/// WebKitGTK 2.48.0 to 2.48.3 end the whole process when a page opens in an offscreen window
/// (WebKit bug 291372, corrected in 2.48.4).
fn crashes_offscreen(version: (c_uint, c_uint, c_uint)) -> bool {
    matches!(version, (2, 48, 0..=3))
}

/// The body of the GTK thread.
fn serve(ready: &mpsc::Sender<Result<&'static Api>>) {
    let api: &'static Api = match Api::load() {
        Ok(api) => Box::leak(Box::new(api)),
        Err(error) => return reply_with(ready, Err(error)),
    };
    // SAFETY: the three take nothing and return a number compiled into the library.
    let version = unsafe {
        (
            (api.webkit_get_major_version)(),
            (api.webkit_get_minor_version)(),
            (api.webkit_get_micro_version)(),
        )
    };
    if crashes_offscreen(version) {
        return reply_with(
            ready,
            Err(Error::Unavailable(
                "this version of the system web view (WebKitGTK) cannot show pages here; update it to 2.48.4 or later",
            )),
        );
    }
    let mut argc: c_int = 0;
    // SAFETY: GTK is initialized once, on this thread, with no arguments.
    let displayed = unsafe { (api.gtk_init_check)(&raw mut argc, std::ptr::null_mut()) };
    if displayed == ffi::FALSE {
        return reply_with(
            ready,
            Err(Error::Unavailable("there is no display for the web view")),
        );
    }
    GTK.with(|cell| *cell.borrow_mut() = Some(Rc::new(Gtk::new(api))));
    reply_with(ready, Ok(api));
    // SAFETY: a main loop of the default context, run on the thread that owns GTK.
    unsafe {
        let main_loop = (api.g_main_loop_new)(std::ptr::null_mut(), ffi::FALSE);
        (api.g_main_loop_run)(main_loop);
    }
}

/// Posts `job` onto the GTK thread's main loop.
pub(crate) fn post_job(api: &'static Api, job: Job) {
    let raw = Box::into_raw(Box::new(job)).cast();
    // SAFETY: `run_job` takes back the box made above, once; the main context runs it.
    unsafe {
        (api.g_idle_add_full)(ffi::PRIORITY_DEFAULT, run_job, raw, None);
    }
}

unsafe extern "C" fn run_job(raw: Ptr) -> ffi::GBool {
    // SAFETY: `raw` is the box `post` made for this call, which runs once.
    let job = *unsafe { Box::from_raw(raw.cast::<Job>()) };
    let gtk = GTK.with(|cell| cell.borrow().clone());
    if let Some(gtk) = gtk {
        job(&gtk);
    }
    ffi::FALSE
}

impl Gtk {
    pub(crate) fn view(&self, id: u64) -> Option<Rc<ViewCtx>> {
        self.views.borrow().get(&id).cloned()
    }
}

/// One page in one pane.
pub struct WebView {
    id: u64,
    backend: &'static Backend,
    shared: Arc<Shared>,
}

impl WebView {
    fn with_view(&self, work: impl FnOnce(&Gtk, &ViewCtx) + Send + 'static) {
        let id = self.id;
        self.backend.post(Box::new(move |gtk| {
            if let Some(view) = gtk.view(id) {
                work(gtk, &view);
            }
        }));
    }

    fn ask_view<T: Send + 'static>(
        &self,
        timeout: Duration,
        work: impl FnOnce(&Gtk, &Rc<ViewCtx>, mpsc::Sender<Result<T>>) + Send + 'static,
    ) -> Result<T> {
        let id = self.id;
        self.backend.ask(timeout, move |gtk, reply| {
            ask_found(gtk, gtk.view(id), reply, work);
        })
    }

    /// Loads an address, or goes back, forward or again.
    pub fn navigate(&self, navigation: Navigation<'_>) -> Result<()> {
        let target = prepare_navigation(&self.shared, navigation)?;
        self.with_view(move |_, view| view.navigate(&target));
        Ok(())
    }

    /// The size the page lays out for, in logical pixels.
    pub fn resize(&self, width: u32, height: u32) {
        self.with_view(move |_, view| view.resize(width, height));
    }

    /// A page drawn off screen is not placed over its pane: the window paints its pictures where
    /// it wants them, and only the size matters.
    pub fn place(&self, placement: Placement) {
        let (width, height) = place_size(&placement);
        self.resize(width, height);
    }

    pub fn pointer(&self, pointer: Pointer, modifiers: Modifiers) {
        self.with_view(move |gtk, view| input::pointer(gtk, view, pointer, modifiers));
    }

    pub fn scroll(&self, scroll: ScrollInput, modifiers: Modifiers) {
        self.with_view(move |gtk, view| {
            view.close_option_menu();
            input::scroll(gtk, view, scroll, modifiers);
        });
    }

    pub fn key(&self, key: KeyInput) {
        self.with_view(move |gtk, view| input::key(gtk, view, key));
    }

    /// The pane has or has lost the keyboard focus.
    pub fn focus(&self, focused: bool) {
        self.with_view(move |gtk, view| input::focus(gtk, view, focused));
    }

    /// Text the person composed or pasted, as the page's own editing takes it.
    pub fn insert_text(&self, text: &str) {
        let text = calls::c_string(text);
        self.with_view(move |_, view| view.edit_with(c"InsertText", text.as_deref()));
    }

    /// Pastes the primary selection after a middle click at `(x, y)` if an editable field is there.
    /// On X11 the web view has already pasted it: there the offscreen window can read it.
    pub fn paste_primary(&self, x: f64, y: f64, text: &str) {
        let Some(text) = calls::c_string(text) else {
            return;
        };
        self.with_view(move |gtk, view| {
            if gtk.on_wayland() {
                calls::paste_primary(view.api, view.webview(), x, y, text);
            }
        });
    }

    pub fn select_all(&self) {
        self.with_view(|_, view| view.edit_with(c"SelectAll", None));
    }

    pub fn delete_selection(&self) {
        self.with_view(|_, view| view.edit_with(c"Delete", None));
    }

    shared_view_calls!();

    /// Takes a picture of what the pane shows, as the engine itself draws it.
    pub fn capture(&self) -> Result<Frame> {
        self.ask_view(CAPTURE_TIMEOUT, move |_, view, reply| {
            view.capture(reply);
        })
    }

    /// Runs a script in the engine's isolated world, where the page cannot see it, and returns
    /// what it returns as text.
    pub fn run_script(&self, source: &str) -> Result<String> {
        let source = calls::c_string(source).ok_or(Error::Page("the script is not text"))?;
        self.ask_view(SCRIPT_TIMEOUT, move |_, view, reply| {
            view.run_script(&source, reply);
        })
    }

    /// Whether the profile holds a cookie for this address.
    pub fn cookies_present(&self, url: &str) -> Result<bool> {
        let url = calls::c_string(url).ok_or(Error::Page("the address is not text"))?;
        self.ask_view(SCRIPT_TIMEOUT, move |_, view, reply| {
            view.cookies_present(&url, reply);
        })
    }
}

impl Drop for WebView {
    fn drop(&mut self) {
        let id = self.id;
        self.backend
            .post(Box::new(move |gtk| view::destroy(gtk, id)));
    }
}

/// The profile's directories, made private to the person.
pub(crate) fn private_directory(path: &std::path::Path) -> Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
        .map_err(|_| Error::Unavailable("the web profile directory cannot be made"))
}

const _: fn() = || {
    fn is_send_and_sync<T: Send + Sync>() {}
    is_send_and_sync::<WebView>();
};

fn prepare_navigation(shared: &Shared, navigation: Navigation<'_>) -> Result<calls::Target> {
    let navigation = shared.checked(navigation)?;
    let target = calls::target(navigation)?;
    shared.sent_to(navigation);
    Ok(target)
}

fn place_size(placement: &Placement) -> (u32, u32) {
    let side = |logical: f64| {
        if logical.is_finite() {
            // The conversion cannot truncate: the sides are bounded by the web view's own limit.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            {
                logical.round().clamp(1.0, 16_384.0) as u32
            }
        } else {
            1
        }
    };
    (side(placement.page.width), side(placement.page.height))
}

#[cfg(test)]
mod tests {
    use super::{crashes_offscreen, place_size, prepare_navigation};
    use crate::{Error, Navigation, PageLimit, Placement, Rect, WindowHandle, shared::Shared};
    use std::sync::Arc;

    #[test]
    fn only_the_versions_that_crash_are_refused() {
        for version in [(2, 48, 0), (2, 48, 3)] {
            assert!(crashes_offscreen(version), "{version:?}");
        }
        for version in [(2, 46, 6), (2, 48, 4), (2, 50, 0), (2, 52, 6)] {
            assert!(!crashes_offscreen(version), "{version:?}");
        }
    }

    #[test]
    fn linux_place_uses_logical_pixels_regardless_of_scale() {
        let make = |width, height, scale| Placement {
            window: WindowHandle(0),
            page: Rect {
                x: 0.0,
                y: 0.0,
                width,
                height,
            },
            clip: Rect::default(),
            scale,
            visible: true,
        };
        assert_eq!(place_size(&make(800.0, 600.0, 2.0)), (800, 600));
        assert_eq!(place_size(&make(800.4, 599.6, 1.5)), (800, 600));
        assert_eq!(place_size(&make(800.0, 600.0, 0.0)), (800, 600));
        assert_eq!(place_size(&make(f64::NAN, f64::INFINITY, 2.0)), (1, 1));
        assert_eq!(place_size(&make(0.0, 20_000.0, 1.0)), (1, 16_384));
    }

    #[test]
    fn linux_navigate_checks_page_limit_without_setting_loading_url() {
        fn same_origin(page: &str, target: &str) -> bool {
            target.starts_with(page)
        }
        let shared = Shared::new(Arc::new(|_| {}));
        shared.set_limit(Some(PageLimit::new("https://app.example/", same_origin)));
        assert_eq!(
            prepare_navigation(&shared, Navigation::Url("https://other.example/")).err(),
            Some(Error::OutsidePage)
        );
        assert_eq!(shared.state().loading_url, None);
        assert!(prepare_navigation(&shared, Navigation::Url("https://app.example/next")).is_ok());
        assert_eq!(
            shared.state().loading_url.as_deref(),
            Some("https://app.example/next")
        );
        assert!(prepare_navigation(&shared, Navigation::Reload).is_ok());
    }
}
