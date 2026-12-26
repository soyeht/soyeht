//! The thread of the web view: a COM apartment of its own and a message loop, which WebView2
//! needs, and a window that only receives the jobs the rest of the program posts. A job runs in
//! the loop, so it runs again inside a wait that pumps messages; nothing here is borrowed across
//! such a wait.

use super::{host, overrides, view::ViewCtx};
use crate::{
    Error, Result,
    shared::{DeadView, await_answer, reply_with},
};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet, VecDeque},
    path::PathBuf,
    rc::Rc,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicIsize, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    GetAvailableCoreWebView2BrowserVersionString, ICoreWebView2Environment,
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx},
        UI::{
            Accessibility::HWINEVENTHOOK,
            WindowsAndMessaging::{
                DefWindowProcW, DispatchMessageW, GetMessageW, HWND_MESSAGE, MSG,
                MsgWaitForMultipleObjects, PM_REMOVE, PeekMessageW, PostMessageW, QS_ALLINPUT,
                TranslateMessage, WM_APP,
            },
        },
    },
    core::{PCWSTR, PWSTR, w},
};

/// The message that says jobs are waiting.
const WM_JOBS: u32 = WM_APP + 1;

pub(super) type Job = Box<dyn FnOnce(&Ui) + Send>;

/// The jobs waiting, and whether the loop that runs them has ended. Both are under one lock, so a
/// job is either queued before the loop's last look at the queue, and dropped by it, or sees that
/// the loop ended and is dropped by whoever posted it: no job is left that nothing will run.
struct Queue {
    jobs: VecDeque<Job>,
    ended: bool,
}

static JOBS: Mutex<Queue> = Mutex::new(Queue {
    jobs: VecDeque::new(),
    ended: false,
});
/// The window that receives the jobs, as the integer its handle is; zero before the thread starts.
static WAKE: AtomicIsize = AtomicIsize::new(0);

/// One environment creation's waiting callers for a user data folder.
type EnvWaiter = mpsc::Sender<Result<(u64, ICoreWebView2Environment)>>;

/// What the web view thread holds. Only that thread touches it.
pub(crate) struct Ui {
    views: RefCell<HashMap<u64, Rc<ViewCtx>>>,
    /// Views retired after `BROWSER_PROCESS_EXITED`, waiting to be recreated on navigation (or
    /// currently recreating across a message-pumping wait).
    dead: RefCell<HashMap<u64, DeadView<Vec<u16>>>>,
    /// One environment for each user data folder, shared by its views, tagged with a generation id.
    environments: RefCell<HashMap<PathBuf, (u64, ICoreWebView2Environment)>>,
    /// Profile folders whose environment is currently being created, with waiters to notify once
    /// the single creation finishes.
    creating_environments: RefCell<HashMap<PathBuf, Vec<EnvWaiter>>>,
    next_env: Cell<u64>,
    /// The private folders whose stale neighbours were removed already.
    scratched: RefCell<HashSet<PathBuf>>,
    /// The hook that follows each window a page sits over, by the window's handle.
    pub(super) hooks: RefCell<HashMap<isize, HWINEVENTHOOK>>,
}

thread_local! {
    static UI: RefCell<Option<Rc<Ui>>> = const { RefCell::new(None) };
}

impl Ui {
    fn new() -> Self {
        Self {
            views: RefCell::new(HashMap::new()),
            dead: RefCell::new(HashMap::new()),
            environments: RefCell::new(HashMap::new()),
            creating_environments: RefCell::new(HashMap::new()),
            next_env: Cell::new(1),
            scratched: RefCell::new(HashSet::new()),
            hooks: RefCell::new(HashMap::new()),
        }
    }

    pub(crate) fn view(&self, id: u64) -> Option<Rc<ViewCtx>> {
        self.views.borrow().get(&id).cloned()
    }

    pub(super) fn add(&self, id: u64, view: Rc<ViewCtx>) {
        self.views.borrow_mut().insert(id, view);
    }

    pub(super) fn remove(&self, id: u64) -> Option<Rc<ViewCtx>> {
        self.views.borrow_mut().remove(&id)
    }

    pub(super) fn put_dead(&self, id: u64, dead: DeadView<Vec<u16>>) {
        self.dead.borrow_mut().insert(id, dead);
    }

    pub(super) fn take_dead(&self, id: u64) -> Option<DeadView<Vec<u16>>> {
        self.dead.borrow_mut().remove(&id)
    }

    pub(super) fn update_dead<R>(
        &self,
        id: u64,
        update: impl FnOnce(&mut DeadView<Vec<u16>>) -> R,
    ) -> Option<R> {
        self.dead.borrow_mut().get_mut(&id).map(update)
    }

    pub(super) fn cancel_dead(&self, id: u64) {
        self.dead.borrow_mut().remove(&id);
    }

    pub(super) fn views(&self) -> Vec<Rc<ViewCtx>> {
        self.views.borrow().values().cloned().collect()
    }

    /// Whether this is the first private page under `root` since the program started.
    pub(super) fn first_use(&self, root: &std::path::Path) -> bool {
        self.scratched.borrow_mut().insert(root.to_path_buf())
    }

    pub(super) fn environment(&self, folder: &PathBuf) -> Option<(u64, ICoreWebView2Environment)> {
        self.environments.borrow().get(folder).cloned()
    }

    /// Joins an in-flight environment creation for `folder` if one is running, returning a receiver
    /// for its outcome; otherwise claims creation for this caller and returns `None`.
    pub(super) fn begin_environment(
        &self,
        folder: &PathBuf,
    ) -> Option<mpsc::Receiver<Result<(u64, ICoreWebView2Environment)>>> {
        let mut creating = self.creating_environments.borrow_mut();
        if let Some(waiters) = creating.get_mut(folder) {
            let (tx, rx) = mpsc::channel();
            waiters.push(tx);
            return Some(rx);
        }
        creating.insert(folder.clone(), Vec::new());
        None
    }

    /// Completes an in-flight environment creation for `folder`, notifying any callers waiting on
    /// it.
    pub(super) fn finish_environment(
        &self,
        folder: &PathBuf,
        result: &Result<(u64, ICoreWebView2Environment)>,
    ) {
        let Some(waiters) = self.creating_environments.borrow_mut().remove(folder) else {
            return;
        };
        for waiter in waiters {
            if waiter.send(result.clone()).is_err() {
                // The waiter timed out and left; there is nobody to tell.
            }
        }
    }

    pub(super) fn keep_environment(
        &self,
        folder: PathBuf,
        environment: ICoreWebView2Environment,
    ) -> u64 {
        let id = self.next_env.get();
        self.next_env.set(id + 1);
        self.environments
            .borrow_mut()
            .insert(folder, (id, environment));
        id
    }

    /// Drops the cached environment for `folder` only if it is still the one tagged `id`.
    pub(super) fn drop_environment(&self, folder: &PathBuf, id: u64) {
        let mut environments = self.environments.borrow_mut();
        if environments
            .get(folder)
            .is_some_and(|(kept, _)| *kept == id)
        {
            environments.remove(folder);
        }
    }
}

/// The calling thread's table, for a callback of the system that has no other way to it.
pub(super) fn current() -> Option<Rc<Ui>> {
    UI.with(|ui| ui.borrow().clone())
}

/// What the start of the thread says, kept while it has not said it, so that a caller whose wait
/// ran out and asks again waits for the same start and does not make a second thread.
static STARTING: Mutex<Option<mpsc::Receiver<Result<()>>>> = Mutex::new(None);

/// Starts the thread and waits until it can take jobs. A machine without the runtime fails here.
pub(super) fn start(timeout: Duration) -> Result<()> {
    overrides::refuse()?;
    let mut starting = STARTING.lock().unwrap_or_else(PoisonError::into_inner);
    if starting.is_none() {
        let (ready, started) = mpsc::channel();
        std::thread::Builder::new()
            .name("soyeht-webview".into())
            .spawn(move || serve(&ready))
            .map_err(|_| Error::Unavailable("the web view thread did not start"))?;
        *starting = Some(started);
    }
    let answer = starting
        .as_ref()
        .map(|started| started.recv_timeout(timeout));
    match answer {
        Some(Ok(result)) => {
            *starting = None;
            result
        }
        Some(Err(mpsc::RecvTimeoutError::Timeout)) | None => Err(Error::Timeout),
        Some(Err(mpsc::RecvTimeoutError::Disconnected)) => {
            *starting = None;
            Err(Error::Closed)
        }
    }
}

/// Runs `job` on the web view thread, after what was posted before it.
pub(super) fn post(job: Job) {
    let mut queue = JOBS.lock().unwrap_or_else(PoisonError::into_inner);
    if queue.ended {
        // The loop has ended: the job is dropped (outside the lock), and whoever waits for it
        // hears that its sender is gone.
        drop(queue);
        drop(job);
        return;
    }
    queue.jobs.push_back(job);
    drop(queue);
    let wake = HWND(WAKE.load(Ordering::Acquire) as *mut std::ffi::c_void);
    // SAFETY: a plain message to a window that lives as long as the thread; a failure means the
    // thread is gone, and the job is never run.
    if unsafe { PostMessageW(Some(wake), WM_JOBS, WPARAM(0), LPARAM(0)) }.is_err() {
        // The thread is gone: a caller that waits for the job is told by its timeout.
    }
}

/// Runs `job` on the web view thread and waits for what it sends back.
pub(super) fn ask<T: Send + 'static>(
    timeout: Duration,
    job: impl FnOnce(&Ui, mpsc::Sender<Result<T>>) + Send + 'static,
) -> Result<T> {
    let (reply, answer) = mpsc::channel();
    post(Box::new(move |ui| job(ui, reply)));
    await_answer(&answer, timeout)
}

/// Waits on the web view thread for `answer`, running the thread's messages meanwhile: a call of
/// WebView2 answers through them.
pub(super) fn wait_for<T>(answer: &mpsc::Receiver<T>, timeout: Duration) -> Result<T> {
    let end = Instant::now() + timeout;
    loop {
        match answer.try_recv() {
            Ok(value) => return Ok(value),
            Err(mpsc::TryRecvError::Disconnected) => return Err(Error::Closed),
            Err(mpsc::TryRecvError::Empty) => {}
        }
        if Instant::now() >= end {
            return Err(Error::Timeout);
        }
        pump(20);
    }
}

/// Handles the messages that are waiting, or waits up to `milliseconds` for one.
fn pump(milliseconds: u32) {
    let mut message = MSG::default();
    // SAFETY: the usual loop of a window thread, on the thread that owns its windows.
    unsafe {
        MsgWaitForMultipleObjects(None, false, milliseconds, QS_ALLINPUT);
        while PeekMessageW(&raw mut message, None, 0, 0, PM_REMOVE).as_bool() {
            if TranslateMessage(&raw const message).as_bool() {
                // A key message that makes a character: nothing is owed for it.
            }
            DispatchMessageW(&raw const message);
        }
    }
}

fn serve(ready: &mpsc::Sender<Result<()>>) {
    match prepare() {
        Ok(()) => reply_with(ready, Ok(())),
        Err(error) => return reply_with(ready, Err(error)),
    }
    let mut message = MSG::default();
    // SAFETY: the loop of this thread, which owns the windows; a quit (0) or an error (-1) ends it.
    unsafe {
        while GetMessageW(&raw mut message, None, 0, 0).0 > 0 {
            if TranslateMessage(&raw const message).as_bool() {
                // A key message that makes a character: nothing is owed for it.
            }
            DispatchMessageW(&raw const message);
        }
    }
    // The loop ended and will not run a job again: every job still queued is dropped, which ends
    // the wait of each caller with `Closed`, and so is every job posted from now on.
    let dropped: Vec<Job> = {
        let mut queue = JOBS.lock().unwrap_or_else(PoisonError::into_inner);
        queue.ended = true;
        queue.jobs.drain(..).collect()
    };
    drop(dropped);
}

/// The apartment, the runtime check, the classes and the window of the jobs.
fn prepare() -> Result<()> {
    // SAFETY: first call on this thread; an apartment of a thread that has one already is kept.
    let apartment = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    if apartment.is_err() {
        return Err(Error::Unavailable(
            "the web view thread could not start COM",
        ));
    }
    // The runtime is asked for before anything else: a machine without it says so here.
    let mut version = PWSTR::null();
    // SAFETY: a null folder asks for the installed runtime; the string it gives is freed below.
    let found =
        unsafe { GetAvailableCoreWebView2BrowserVersionString(PCWSTR::null(), &raw mut version) };
    found
        .map_err(|_| Error::Unavailable("the Microsoft Edge WebView2 runtime is not installed"))?;
    webview2_com::take_pwstr(version);
    host::register_hosts()?;
    let wake = make_wake_window()?;
    WAKE.store(wake.0 as isize, Ordering::Release);
    UI.with(|ui| *ui.borrow_mut() = Some(Rc::new(Ui::new())));
    Ok(())
}

fn make_wake_window() -> Result<HWND> {
    host::register_class(w!("SoyehtNextWebJobs"), Some(wake_proc))?;
    host::create_window(
        w!("SoyehtNextWebJobs"),
        Default::default(),
        Default::default(),
        (0, 0),
        Some(HWND_MESSAGE),
    )
}

unsafe extern "system" fn wake_proc(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if message == WM_JOBS {
        run_jobs();
        return LRESULT(0);
    }
    // SAFETY: the default procedure of the system, with this call's own arguments.
    unsafe { DefWindowProcW(window, message, w, l) }
}

/// Runs every waiting job. The queue is not held while one runs: a job may wait, and post.
fn run_jobs() {
    let Some(ui) = current() else {
        return;
    };
    loop {
        let job = JOBS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .jobs
            .pop_front();
        match job {
            Some(job) => job(&ui),
            None => return,
        }
    }
}
