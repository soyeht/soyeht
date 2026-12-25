//! The engine handle the application holds: a supervisor thread that keeps one connection
//! alive, and a worker thread that carries out commands in the order they were issued.

mod connect;
mod packages;
mod remote;
mod supervise;
mod wire;

use self::connect::Target;
pub use self::packages::PackageFolder;
use self::supervise::supervise;
#[cfg(test)]
use self::supervise::{connection_opened, note_connection, settle_service_change};
use self::wire::Said;
pub use self::wire::Wire;
use crate::{
    Error, Result,
    autostart::Autostart,
    avatar_settings, catalogue,
    commands::{self, Command},
    device::Credential,
    editor,
    event::Event,
    folder_picker,
    input_send::PaneInputs,
    keep_awake,
    machines::{self, Gate, Held},
    r#move::Inbox,
    paging, pairing, preferences,
    rpc::Rpc,
    session::EventSink,
    state::State,
    web_host::Host,
    writing,
};
use soyeht_platform::log::Failure;
use soyeht_protocol::{
    EngineStatusParams, PaneInputResult, Request,
    client_policy::{self, CLIENT_NAME_DESKTOP, CLIENT_NAME_DESKTOP_DEV},
};
use std::{
    fmt::Display,
    path::PathBuf,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

/// The `client` name sent in `hello`: `desktop` in a release build, `desktop-dev` in a debug one,
/// so the engine's log tells a person's window from a developer's.
pub const CLIENT_NAME: &str = if cfg!(debug_assertions) {
    CLIENT_NAME_DESKTOP_DEV
} else {
    CLIENT_NAME_DESKTOP
};
/// How often a wait before reconnecting looks at whether the application has stopped.
const WAIT_SLICE: Duration = Duration::from_millis(100);
/// Engine events waiting for the interface. When it is full the reader waits, which stops it
/// taking bytes off the socket, so output the interface cannot draw fast enough slows the
/// engine down instead of growing memory.
const EVENT_QUEUE: usize = 1024;
/// Commands waiting for the worker. Keystrokes are merged, so reaching this means the engine
/// has stopped answering.
const COMMAND_QUEUE: usize = 1024;

#[derive(Default)]
struct Shared {
    rpc: Mutex<Option<Arc<Rpc>>>,
    stopped: Arc<AtomicBool>,
    /// The browser of this window, which answers the engine's `web.command`; none when the window
    /// has no web view.
    host: Option<Arc<Host>>,
    /// The engine refused the web host role (another window holds it): the next connection does
    /// not claim it.
    host_refused: AtomicBool,
    /// The person is changing whether Soyeht starts at login, and turning it off ends the engine
    /// (`soyeht service uninstall`): the supervisor starts none until the change is over.
    service_changing: AtomicBool,
    /// Asked which engine answered, before anything is said to it; none for an engine whose
    /// identity nothing checks.
    gate: Option<Gate>,
    /// The set of machines held this engine's connection: the next end of it, or the next
    /// connection, is a hold.
    held: Mutex<Option<Held>>,
    /// A change ended since the supervisor last looked: the uninstall record it left is the
    /// person's own doing, not another's.
    service_changed: AtomicBool,
    /// The person asked to dial again: the wait for the next try ends, whatever it waits for, and
    /// its waits start over.
    again: AtomicBool,
    /// The `move.updated` events of the connections, which the carrier of a move reads.
    moves: Arc<Inbox>,
    /// What the engine said of itself on its last connection; none while it has not answered.
    said: Mutex<Option<Said>>,
    /// The system woke: only a wait for a timer ends. A route that waits for the person is not
    /// dialled by it (contract 22, section 4.5).
    nudged: AtomicBool,
    /// A connection is open, or being opened, and none of the requests above means anything to it.
    connected: AtomicBool,
    /// The connection being opened or served, which a hold closes at any point of it, the
    /// handshake included.
    closer: Mutex<Option<Arc<Rpc>>>,
    /// The engine of the last connection offered `pairing-code`: it asks for the person's code, and
    /// applies the rules that come with it (ADR 0164).
    asks_for_code: AtomicBool,
    /// The engine is on another machine (`ssh` or paired): the window's own browser, its data
    /// folder and its signed app are not that engine's (contract 22, section 7).
    remote: bool,
    /// The connection is `ssh` to a Mac, where the engine runs as the unsigned local program: what
    /// only the signed app may do is refused for the role, and said so (contract 22, section 3).
    /// It comes from the `system` the remote engine's own welcome names, so it is that engine's
    /// word: it chooses the words of a refusal and nothing else.
    signed_app_machine: AtomicBool,
    /// The last welcome named a Mac: like the above, it only chooses words.
    on_a_mac: AtomicBool,
    /// The folder of avatar packages these commands work in.
    packages: PackageFolder,
    /// The set of machines is removing this one: the connection's end is its doing, and nothing is
    /// dialled or told after it.
    retired: AtomicBool,
}

impl Shared {
    fn rpc(&self) -> Option<Arc<Rpc>> {
        self.rpc
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn set(&self, rpc: Option<Arc<Rpc>>) {
        *self.rpc.lock().unwrap_or_else(PoisonError::into_inner) = rpc;
    }

    /// Makes `rpc` the connection a hold closes. A hold that came before is acted on now: the
    /// hold and this publish meet in one of the two orders, and either way one sees the other.
    fn arm(&self, rpc: &Arc<Rpc>) {
        *self.closer.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::clone(rpc));
        if self
            .held
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
        {
            rpc.close();
        }
    }

    fn disarm(&self) {
        *self.closer.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    /// The hold the set of machines put on this engine, if any, which is then over.
    fn take_hold(&self) -> Option<Held> {
        self.held
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }
}

/// Asks a live route one cheap request after a wake, and ends it when nothing answers. An
/// engine that answers with a refusal has answered.
fn probe(rpc: &Rpc, shared: &Shared) {
    let status = Request::EngineStatus(EngineStatusParams {});
    let answered = matches!(
        rpc.call_within(
            &status,
            Duration::from_millis(client_policy::MACHINE_PROBE_MS)
        ),
        Ok(_) | Err(Error::Remote(_))
    );
    if !answered {
        shared.nudged.store(true, Ordering::Relaxed);
        rpc.close();
    }
}

pub struct Engine {
    shared: Arc<Shared>,
    commands: mpsc::SyncSender<Command>,
    /// Fetches wait in a queue of their own, served by a second worker, and folder listings in
    /// another, served by a third ([`commands::Lane`]).
    fetches: mpsc::SyncSender<Command>,
    listings: mpsc::SyncSender<Command>,
}

impl Engine {
    /// Starts connecting. Everything that happens arrives on the returned receiver.
    pub fn start(socket: PathBuf) -> (Self, async_channel::Receiver<Event>) {
        Self::start_with(socket, Autostart::Off)
    }

    /// [`start`](Self::start), starting an engine when none answers and `autostart` says so.
    pub fn start_with(
        socket: PathBuf,
        autostart: Autostart,
    ) -> (Self, async_channel::Receiver<Event>) {
        Self::start_hosted(socket, autostart, None)
    }

    /// [`start_with`](Self::start_with), the window's browser being the engine's web host: the
    /// engine's agents read the window's web panes through `host`. Only one window at a time is
    /// the host; another that connects while one is gives the role up and runs without it.
    pub fn start_hosted(
        socket: PathBuf,
        autostart: Autostart,
        host: Option<Arc<Host>>,
    ) -> (Self, async_channel::Receiver<Event>) {
        Self::start_gated(socket, autostart, host, None)
    }

    /// [`start_hosted`](Self::start_hosted), asking `gate` which engine answered before anything is
    /// said to it (contract 22, section 3): the local engine's id is what a machine that answers
    /// with the same one is compared with.
    pub fn start_gated(
        socket: PathBuf,
        autostart: Autostart,
        host: Option<Arc<Host>>,
        gate: Option<Gate>,
    ) -> (Self, async_channel::Receiver<Event>) {
        Self::spawn(
            Target::Local(socket),
            autostart,
            host,
            CLIENT_NAME,
            gate,
            PackageFolder::Profile,
        )
    }

    /// Starts connecting as a paired device (ADR 0134) to the engine the credential names, as the
    /// client `client`. Access the engine refuses ends the reconnecting: the application is told
    /// (`Event::Problem`, with the engine's kind as its cause) and pairs again. `packages` is
    /// where its avatar packages are kept: the profile's folder for a client with this one engine.
    pub fn start_device(
        credential: Credential,
        client: &'static str,
        gate: Option<Gate>,
        packages: PackageFolder,
    ) -> (Self, async_channel::Receiver<Event>) {
        Self::spawn(
            Target::Device(credential),
            Autostart::Off,
            None,
            client,
            gate,
            packages,
        )
    }

    /// Starts connecting to the engine of the machine `target` names, through the program `program`
    /// (the system's `ssh`, see [`machines::program`]) (contract 22, section 4). The window's
    /// browser is never offered on this route. A route that needs the person (a sign-in, a host
    /// key, an install) is not dialled again until [`try_again`](Self::try_again). `packages` is
    /// as for [`start_device`](Self::start_device).
    pub fn start_ssh(
        program: PathBuf,
        target: machines::Target,
        gate: Option<Gate>,
        packages: PackageFolder,
    ) -> (Self, async_channel::Receiver<Event>) {
        Self::spawn(
            Target::Ssh { program, target },
            Autostart::Off,
            None,
            CLIENT_NAME,
            gate,
            packages,
        )
    }

    fn spawn(
        target: Target,
        autostart: Autostart,
        host: Option<Arc<Host>>,
        client: &'static str,
        gate: Option<Gate>,
        packages: PackageFolder,
    ) -> (Self, async_channel::Receiver<Event>) {
        let (events, inbox) = async_channel::bounded(EVENT_QUEUE);
        let (commands, queue) = mpsc::sync_channel(COMMAND_QUEUE);
        let (fetches, fetch_queue) = mpsc::sync_channel(COMMAND_QUEUE);
        let (listings, listing_queue) = mpsc::sync_channel(COMMAND_QUEUE);
        let shared = Arc::new(Shared {
            host,
            gate,
            remote: !target.is_local(),
            packages,
            ..Shared::default()
        });
        {
            let (shared, events) = (Arc::clone(&shared), events.clone());
            std::thread::spawn(move || supervise(&target, client, &autostart, &events, &shared));
        }
        // One worker for what the person does, one for fetching: a transcript per pane, usage and
        // the harness list queue up at every connection and must not delay a keystroke. One for
        // folder listings, which must not delay a fetch.
        for queue in [queue, fetch_queue, listing_queue] {
            let (shared, events) = (Arc::clone(&shared), events.clone());
            std::thread::spawn(move || work(&queue, &events, &shared));
        }
        (
            Self {
                shared,
                commands,
                fetches,
                listings,
            },
            inbox,
        )
    }

    /// This engine as the carrier of a move reads it (contract 26, section 10.1).
    pub fn wire(&self) -> Wire {
        Wire::new(Arc::clone(&self.shared))
    }

    /// Queues a command. It runs after the ones before it. Never blocks the interface: when the
    /// queue is full the command is refused and the caller tells the user.
    pub fn send(&self, command: Command) -> Result<()> {
        let queue = match command.lane() {
            commands::Lane::Commands => &self.commands,
            commands::Lane::Fetches => &self.fetches,
            commands::Lane::Listings => &self.listings,
        };
        if let Some(wait) = command.delay() {
            let queue = queue.clone();
            std::thread::spawn(move || {
                std::thread::sleep(wait);
                // The worker is gone only when the application quits.
                if queue.send(command).is_err() {
                    soyeht_platform::log::event("desktop.delayed_command_dropped", &[]);
                }
            });
            return Ok(());
        }
        Ok(queue.try_send(command)?)
    }

    /// [`send`](Self::send) for a command whose answer `state` waits for: a read of the harness
    /// list is marked there as running, or as failed when the queue refuses it. A caller that
    /// applies the answers on another thread holds `state` locked across this, so no answer is
    /// applied before its read is marked.
    pub fn send_for(&self, state: &mut State, command: Command) -> Result<()> {
        let reads_harnesses = matches!(command, Command::LoadHarnesses { .. });
        let sent = self.send(command);
        if reads_harnesses {
            if sent.is_ok() {
                state.harness_read_started();
            } else {
                state.harness_read_refused();
            }
        }
        sent
    }

    /// Drops the current connection so the supervisor reconnects and starts again from a fresh
    /// snapshot, for when the replica can no longer be trusted.
    pub fn resync(&self) {
        if let Some(rpc) = self.shared.rpc() {
            rpc.close();
        }
    }

    /// Dials again now, whatever wait the supervisor is in, and starts its waits over: the
    /// person's own request, which also ends a hold. A connection that is open needs none.
    pub fn try_again(&self) {
        if self.shared.connected.load(Ordering::Relaxed) {
            return;
        }
        self.shared.take_hold();
        self.shared.again.store(true, Ordering::Relaxed);
    }

    /// The client's system woke, or says that its network path changed (contract 22, section 8).
    /// A route that is waiting for a timer is dialled at once and its waits start over; one that
    /// waits for the person (a sign-in, a host key, a hold) stays as it is. A route that is live
    /// is asked one cheap request and given `machineProbeMs` to answer: an answer leaves it
    /// alone, and none ends it and dials at once.
    pub fn wake(&self) {
        let Some(rpc) = self.shared.rpc() else {
            if !self.shared.connected.load(Ordering::Relaxed) {
                self.shared.nudged.store(true, Ordering::Relaxed);
            }
            return;
        };
        let shared = Arc::clone(&self.shared);
        std::thread::spawn(move || probe(&rpc, &shared));
    }

    /// One request on the connection that is open, answered within `deadline`; none is open is
    /// [`Error::Disconnected`]. It waits, so it is not for the interface's own thread.
    pub fn ask(&self, request: &Request, deadline: Duration) -> Result<serde_json::Value> {
        self.shared
            .rpc()
            .ok_or(Error::Disconnected)?
            .call_within(request, deadline)
    }

    /// Whether the engine of the last connection asks for the person's code to pair a device, which
    /// also means it refuses a revoked device's node for a day.
    pub fn asks_for_code(&self) -> bool {
        self.shared.asks_for_code.load(Ordering::Relaxed)
    }

    /// The way for the set of machines to close this engine's connection from outside.
    pub fn holder(&self) -> Holder {
        Holder(Arc::clone(&self.shared))
    }

    /// Marks the start of a change of the login service, which the person asked for in this
    /// window. While the returned value lives, the engine that goes away with it is not started
    /// again, and when it is dropped the record an uninstall left is taken as the person's own, so
    /// the window starts an engine of its own (no service is registered any more) instead of
    /// saying that Soyeht was uninstalled.
    pub fn service_change(&self) -> ServiceChange {
        self.shared.service_changing.store(true, Ordering::Relaxed);
        ServiceChange(Arc::clone(&self.shared))
    }

    /// Stops dialling and telling, ahead of a request that ends the connection for good: the set of
    /// machines removes this one, and the refusal its next `hello` would get is not news.
    pub(crate) fn retire(&self) {
        self.shared.retired.store(true, Ordering::Release);
    }

    #[cfg(test)]
    pub(crate) fn packages(&self) -> &PackageFolder {
        &self.shared.packages
    }

    /// Ends the connection and stops reconnecting.
    pub fn stop(&self) {
        self.shared.stopped.store(true, Ordering::Relaxed);
        self.resync();
    }
}

/// Holds an engine until the person asks to dial again: the set of machines found that another
/// connection reaches the same engine (contract 22, section 3). It closes the connection, and one
/// that comes before the person asks is refused the same way.
#[derive(Clone)]
pub struct Holder(Arc<Shared>);

impl Holder {
    pub fn hold(&self, held: Held) {
        *self.0.held.lock().unwrap_or_else(PoisonError::into_inner) = Some(held);
        let closer = self
            .0
            .closer
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(rpc) = closer {
            rpc.close();
        }
    }
}

/// A change of the login service under way ([`Engine::service_change`]).
pub struct ServiceChange(Arc<Shared>);

impl ServiceChange {
    /// The change is over. `uninstalled` says that it ended the services with an uninstall (turning
    /// the setting off did): the record that left is then the person's own doing, which the window
    /// takes as its baseline. A change that did not (turning on, or a failure) leaves the flag as
    /// it was, so an uninstall by someone else later is not taken for this one.
    pub fn finish(self, uninstalled: bool) {
        if uninstalled {
            self.0.service_changed.store(true, Ordering::Relaxed);
        }
    }
}

impl Drop for ServiceChange {
    fn drop(&mut self) {
        self.0.service_changing.store(false, Ordering::Relaxed);
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The next command, pruning the senders of panes that have gone quiet while it waits.
fn next_command(queue: &mpsc::Receiver<Command>, inputs: &mut PaneInputs) -> Option<Command> {
    loop {
        let Some(wait) = inputs.next_prune() else {
            // ignored: every sender is gone: the application is quitting.
            return queue.recv().ok();
        };
        match queue.recv_timeout(wait) {
            Ok(command) => return Some(command),
            Err(mpsc::RecvTimeoutError::Timeout) => inputs.prune_idle(),
            Err(mpsc::RecvTimeoutError::Disconnected) => return None,
        }
    }
}

fn work(queue: &mpsc::Receiver<Command>, events: &EventSink, shared: &Arc<Shared>) {
    let mut carry = None;
    let mut inputs = pane_inputs(events, shared);
    loop {
        let next = match carry.take() {
            Some(command) => command,
            None => match next_command(queue, &mut inputs) {
                Some(command) => command,
                // Every sender is gone: the application is quitting.
                None => return,
            },
        };
        let command = commands::coalesce(next, queue, &mut carry);
        let command = if shared.remote {
            remote::without_local_face(command)
        } else {
            command
        };
        // Typing goes to a sender of the pane's own, so a terminal that takes no input holds
        // back neither the commands behind it nor another pane's keys.
        let command = match command {
            Command::Input { pane_id, bytes } => {
                if let Err(error) = inputs.send(&pane_id, bytes)
                    && !report(events, &error)
                {
                    return;
                }
                continue;
            }
            Command::ClosePane { pane_id } => {
                inputs.close(&pane_id);
                Command::ClosePane { pane_id }
            }
            other => other,
        };
        match packages::run(shared, &command, events) {
            Some(true) => continue,
            Some(false) => return,
            None => {}
        }
        let refused = shared
            .remote
            .then(|| remote::not_offered(&command))
            .flatten();
        let outcome = match (refused, shared.rpc()) {
            (Some(words), _) => Err(Error::NotOffered(words)),
            (None, Some(rpc)) => execute(&rpc, &command),
            (None, None) => Err(Error::Disconnected),
        };
        let delivered = match outcome {
            Ok(Some(event)) => events.send_blocking(event).is_ok(),
            Ok(None) => true,
            Err(error) => {
                // A request to open a pane that failed releases what waited for it.
                let released = command.ticket().is_none_or(|ticket| {
                    events.send_blocking(Event::OpenFailed { ticket }).is_ok()
                });
                // An editor command that failed leaves the replica waiting for its answer.
                let mac = shared.on_a_mac.load(Ordering::Relaxed);
                let told = command
                    .failure(&error)
                    .map(|event| folder_picker::told_of(event, &error, mac))
                    .is_none_or(|event| events.send_blocking(event).is_ok());
                // What only the signed app of the engine's own machine may do is said as that,
                // wherever the command would have shown its failure.
                let signed_app_only = shared.signed_app_machine.load(Ordering::Relaxed)
                    && remote::signed_app_only(&command, &error);
                // A file the engine refused as text is told in its pane, not as a problem.
                released
                    && told
                    && if signed_app_only {
                        report_as(events, &error, client_policy::MACHINE_SIGNED_APP_ONLY)
                    } else {
                        command.failure_is_shown_in_place(&error) || report(events, &error)
                    }
            }
        };
        if !delivered {
            return;
        }
    }
}

/// Tells the user. False when the application is gone and nobody can be told.
fn report<E: Failure + Display>(events: &EventSink, error: &E) -> bool {
    report_as(events, error, &error.to_string())
}

/// As [`report`], in `words` and not in the error's own.
fn report_as<E: Failure>(events: &EventSink, error: &E, words: &str) -> bool {
    events
        .send_blocking(Event::Problem {
            cause: error.failure_kind(),
            message: words.to_owned(),
        })
        .is_ok()
}

fn execute(rpc: &Rpc, command: &Command) -> Result<Option<Event>> {
    match command {
        Command::Editor(editor) => return editor::commands::run(rpc, editor),
        Command::Writing(writing) => return writing::commands::run(rpc, writing),
        Command::Pairing(command) => return pairing::run(rpc, command),
        Command::Avatar(command) => return avatar_settings::run(rpc, command),
        Command::KeepAwake(command) => return keep_awake::run(rpc, command),
        Command::LoadQueue { pane_id } => return paging::queue(rpc, pane_id).map(Some),
        Command::LoadTasks { workspace_id } => return paging::tasks(rpc, workspace_id).map(Some),
        Command::LoadHarnesses { rescan } => return paging::harnesses(rpc, *rescan).map(Some),
        // A harness whose models cannot be read is told apart from a failed request: the
        // popover says so beside that harness and offers to try again.
        Command::LoadCatalogue { harness } => {
            return Ok(Some(match catalogue::load(rpc, harness) {
                Ok(catalogue) => Event::Catalogue {
                    harness: harness.clone(),
                    catalogue,
                },
                Err(error) => Event::CatalogueFailed {
                    harness: harness.clone(),
                    reason: error.to_string(),
                },
            }));
        }
        Command::LoadPreferences { harnesses } => {
            return preferences::load(rpc, harnesses)
                .map(|loaded| Some(Event::Preferences(loaded)));
        }
        _ => {}
    }
    match commands::request(command) {
        Some(request) => {
            let result = rpc.call_with_uploads(&request, &commands::uploads(command))?;
            commands::outcome(command, result)
        }
        None => Ok(None),
    }
}

/// The senders of the typing of each pane: each request goes to the engine on the connection the
/// application has when it is sent, with a new idempotency key (`input_send`).
fn pane_inputs(events: &EventSink, shared: &Arc<Shared>) -> PaneInputs {
    let shared = Arc::clone(shared);
    let events = events.clone();
    PaneInputs::new(
        move |pane_id, piece| {
            let rpc = shared.rpc().ok_or(Error::Disconnected)?;
            let result = rpc.call(&commands::input_request(pane_id, piece))?;
            let accepted = serde_json::from_value::<PaneInputResult>(result)?.accepted_bytes;
            Ok(usize::try_from(accepted).unwrap_or(usize::MAX))
        },
        move |error| {
            // Nobody is left to tell when the application is gone.
            report(&events, error);
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        autostart::{Plan, Watch},
        reconnect::Backoff,
    };

    fn absent_socket(name: &str) -> (PathBuf, PathBuf) {
        let directory =
            std::env::temp_dir().join(format!("soyeht-engine-start-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        (directory.join("engine.sock"), directory)
    }

    #[test]
    fn a_connection_that_was_made_allows_the_next_start_and_counts_as_an_engine() {
        let (_, directory) = absent_socket("wiring");
        std::fs::write(directory.join(soyeht_platform::fs::ENGINE_LOCK), "1").unwrap();
        let mut watch = Watch::begin(&Autostart::in_directory(directory.clone(), None));
        let mut backoff = Backoff::default();
        let first = backoff.next();
        backoff.next();
        let mut may_start = false;
        // Nothing connected: nothing changes, and the data deleted is not an uninstall yet.
        note_connection(false, &mut backoff, &mut may_start, &mut watch);
        std::fs::remove_file(directory.join(soyeht_platform::fs::ENGINE_LOCK)).unwrap();
        assert!(!may_start);
        assert!(!watch.uninstalled());
        // A connection that was made.
        note_connection(true, &mut backoff, &mut may_start, &mut watch);
        assert!(may_start);
        assert_eq!(backoff.next(), first);
        assert!(watch.uninstalled(), "the window had an engine");
        std::fs::remove_dir_all(&directory).unwrap();
    }

    fn next(inbox: &async_channel::Receiver<Event>) -> Event {
        inbox.recv_blocking().unwrap()
    }

    #[test]
    fn a_change_of_the_login_service_holds_the_start_back_and_is_accepted_when_it_ends() {
        let shared = Arc::new(Shared::default());
        assert!(!settle_service_change(&shared), "nothing changed");
        let change = ServiceChange(Arc::clone(&shared));
        shared.service_changing.store(true, Ordering::Relaxed);
        let waiting = {
            let shared = Arc::clone(&shared);
            std::thread::spawn(move || settle_service_change(&shared))
        };
        std::thread::sleep(WAIT_SLICE * 3);
        assert!(!waiting.is_finished(), "the start waits for the change");
        change.finish(true);
        assert!(
            waiting.join().unwrap(),
            "and then takes its record as its own"
        );
        assert!(!settle_service_change(&shared), "once");
    }

    #[test]
    fn a_change_that_is_not_an_uninstall_leaves_nothing_to_accept() {
        let shared = Arc::new(Shared::default());
        shared.service_changing.store(true, Ordering::Relaxed);
        ServiceChange(Arc::clone(&shared)).finish(false);
        assert!(!settle_service_change(&shared));
        // Dropped with no word, as a failed change is: the same.
        shared.service_changing.store(true, Ordering::Relaxed);
        drop(ServiceChange(Arc::clone(&shared)));
        assert!(!settle_service_change(&shared));
    }

    #[test]
    fn an_uninstall_by_someone_else_after_a_change_and_a_connection_is_not_taken_for_the_persons() {
        let (_, directory) = absent_socket("stale");
        let autostart = Autostart::in_directory(directory.clone(), None);
        let mut watch = Watch::begin(&autostart);
        let shared = Arc::new(Shared::default());
        // The person turned the setting off while no engine was connected.
        shared.service_changing.store(true, Ordering::Relaxed);
        ServiceChange(Arc::clone(&shared)).finish(true);
        // Then an engine answered, and later a terminal's `soyeht uninstall` ended it.
        connection_opened(&shared);
        soyeht_platform::fs::mark_uninstalled(&directory).unwrap();
        if settle_service_change(&shared) {
            watch.accept_current();
        }
        assert!(watch.uninstalled(), "the window does not start an engine");
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn a_window_that_stops_does_not_wait_for_a_change() {
        let shared = Shared::default();
        shared.service_changing.store(true, Ordering::Relaxed);
        shared.stopped.store(true, Ordering::Relaxed);
        assert!(!settle_service_change(&shared));
    }

    #[test]
    fn an_engine_that_cannot_be_found_is_started_once_and_the_failure_is_told() {
        let (socket, directory) = absent_socket("missing");
        let plan = Plan {
            directory: directory.clone(),
            programs: Some(directory.join("no-programs")),
        };
        let (engine, inbox) = Engine::start_with(socket, Autostart::On(plan));
        assert!(matches!(next(&inbox), Event::Disconnected(_)));
        assert!(matches!(next(&inbox), Event::Starting));
        let Event::Problem { cause, message } = next(&inbox) else {
            panic!("expected the problem");
        };
        assert!(message.contains("soyeht-engine"), "{message}");
        assert_eq!(cause, "missing_program");
        assert!(matches!(next(&inbox), Event::Disconnected(_)));
        // The retry that follows does not start again: it only reports the engine missing.
        assert!(matches!(next(&inbox), Event::Disconnected(_)));
        std::thread::sleep(Duration::from_millis(300));
        engine.stop();
        // Nothing queued behind it starts an engine or tells of a failure.
        while let Ok(event) = inbox.try_recv() {
            assert!(
                matches!(event, Event::Disconnected(_)),
                "unexpected {event:?}"
            );
        }
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn without_a_start_the_engine_that_is_missing_is_only_reported() {
        let (socket, directory) = absent_socket("off");
        let (engine, inbox) = Engine::start_with(socket, Autostart::Off);
        assert!(matches!(next(&inbox), Event::Disconnected(_)));
        assert!(matches!(next(&inbox), Event::Disconnected(_)));
        engine.stop();
        std::fs::remove_dir_all(&directory).unwrap();
    }
}
