//! Following the folders the project panel shows, from operating-system file
//! events.
//!
//! Each watched workspace gets one recursive watcher (FSEvents on macOS,
//! inotify on Linux, through the `notify` crate). Its callback only queues the
//! event; the engine loop drains the queue, maps each path to the folder that
//! lists it, and waits until the burst settles before it reads those folders.
//! A folder is announced only when its listing fingerprint changed (its entries
//! or an ignore file at or above it), so an event that left the listing alone (a
//! file written in place) costs one `read_dir` and sends nothing. Where no watcher can start, that workspace
//! falls back to reading its watched folders once a second. With events and no
//! changes on disk, the engine touches no folder at all.

use super::{
    project_files::is_save_temporary,
    project_paths::{IGNORE_FILES, ProjectRoot},
    project_tree::project_error,
};
use crate::{
    core::Core,
    errors::{self, Result},
    file_events::{Burst, EventStream},
    model,
    tick_due::{Next, Retry},
};
use soyeht_platform::log::Failure as _;
use soyeht_protocol::{ProjectTreeChangedEvent, event, limits::PROJECT_TREE_WATCHES};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::{Path, PathBuf},
    sync::{Arc, mpsc::TryRecvError},
    thread,
};

/// The fallback reads every watched folder at this period.
const POLL_INTERVAL_MS: i64 = 1_000;
/// What the background job and disk hook call a watched-folder read.
pub(super) const WATCH_WORK: &str = "project.watch";

fn job_key(workspace_id: &str) -> String {
    format!("{WATCH_WORK}:{workspace_id}")
}

type Folders = BTreeMap<String, Option<u64>>;
type Listed = BTreeMap<String, (u64, Option<u64>)>;
type Fingerprints = Vec<(String, Option<u64>)>;
type Dirty = BTreeMap<String, Option<Touched>>;

pub(super) struct Watch {
    generation: u64,
    fingerprints: Folders,
}

/// Folders each connection shows, with the fingerprint last seen, and the
/// event source of each watched workspace.
#[derive(Default)]
pub struct Watches {
    pub(super) folders: BTreeMap<(String, String), Watch>,
    /// Fingerprints last returned by `project.tree.list` per `(connection, workspace_id)`,
    /// bounded to `PROJECT_TREE_WATCHES` folders each.
    listed: BTreeMap<(String, String), Listed>,
    listed_seq: u64,
    sources: BTreeMap<String, Source>,
    /// Workspace → what events touched; `None` means every folder.
    dirty: Dirty,
    /// Settled changes waiting for a workspace's background read to finish.
    pending: Dirty,
    retries: BTreeMap<String, Retry>,
    burst: Burst,
    poll_due_ms: i64,
    /// Raised by the event streams it starts, so the tick reads what they report.
    kick: Arc<tokio::sync::Notify>,
    /// Folder listings read since the engine started; tests assert idleness.
    reads: u64,
    /// Counts the turns that took events out of `dirty` or dropped a source. A request that
    /// listed its folders off the lock while one happened may have missed an event.
    epoch: u64,
    /// Incremented whenever a watch is installed or replaced, so an in-flight read publishes
    /// nothing stale to a newer watch.
    generation: u64,
    #[cfg(test)]
    pub(super) force_polling: bool,
}

pub(super) enum Source {
    Events { root: PathBuf, stream: EventStream },
    Polling,
}

impl Watches {
    /// What a request needs before it leaves the lock: how to start the event source of
    /// `workspace_id` (`None` when it has one) and the epoch to hand back to
    /// [`Watches::adopt`].
    pub(super) fn plan(&self, workspace_id: &str) -> Plan {
        let starter = if self.sources.contains_key(workspace_id) {
            None
        } else {
            #[cfg(test)]
            let starter: Starter = if self.force_polling {
                |_, _| Source::Polling
            } else {
                start_source
            };
            #[cfg(not(test))]
            let starter: Starter = start_source;
            Some(starter)
        };
        Plan {
            starter,
            epoch: self.epoch,
            kick: Arc::clone(&self.kick),
        }
    }

    /// The signal the event streams of this follower raise (see [`Core::open`]).
    pub(crate) fn kicked_by(&mut self, kick: Arc<tokio::sync::Notify>) {
        self.kick = kick;
    }

    /// When the tick must look at the folders again: when the burst in progress is ready to be
    /// read, and the next probe while a workspace has no event source. Events themselves
    /// kick the tick.
    pub(crate) fn next_due_ms(&self) -> Option<i64> {
        let polling = self
            .sources
            .values()
            .any(|source| matches!(source, Source::Polling))
            .then_some(self.poll_due_ms);
        [self.burst.due_ms(), polling].into_iter().flatten().min()
    }

    /// Keeps the source a request started, once it is back under the lock, and returns the
    /// one that is not needed so the caller drops it after the lock is released. The folders
    /// the request listed may be older than the source that stays, or than a turn that
    /// consumed events meanwhile: a change in between is in no event and in no fingerprint,
    /// so then every folder is read once more.
    fn adopt(
        &mut self,
        workspace_id: &str,
        started: Option<Source>,
        epoch: u64,
        now: i64,
    ) -> Option<Source> {
        let (reread, surplus) = match (self.sources.contains_key(workspace_id), started) {
            (false, Some(source)) => {
                self.insert_source(workspace_id, source);
                (false, None)
            }
            (false, None) => {
                self.insert_source(workspace_id, Source::Polling);
                (true, None)
            }
            (true, Some(source)) => (true, Some(source)),
            (true, None) => (self.epoch != epoch, None),
        };
        if reread {
            self.reread(workspace_id, now);
        }
        surplus
    }

    fn reread(&mut self, workspace_id: &str, now: i64) {
        self.dirty.insert(workspace_id.to_owned(), None);
        self.burst.note(now);
    }

    fn insert_source(&mut self, workspace_id: &str, source: Source) {
        self.sources.insert(workspace_id.to_owned(), source);
    }

    /// Replaces the file-event stream of `workspace_id` with a channel the
    /// test feeds, so event handling runs without the operating system.
    #[cfg(test)]
    pub(super) fn inject_events(
        &mut self,
        workspace_id: &str,
        root: &Path,
    ) -> std::sync::mpsc::Sender<notify::Result<notify::Event>> {
        let (sender, events) = std::sync::mpsc::channel();
        let source = Source::Events {
            root: root.to_owned(),
            stream: EventStream::fed(events),
        };
        self.insert_source(workspace_id, source);
        sender
    }

    pub(super) fn record_listed(
        &mut self,
        key: (String, String),
        path: String,
        fingerprint: Option<u64>,
    ) {
        self.listed_seq += 1;
        let seq = self.listed_seq;
        let entries = self.listed.entry(key).or_default();
        if !entries.contains_key(&path)
            && entries.len() >= PROJECT_TREE_WATCHES
            && let Some(oldest) = entries
                .iter()
                .min_by_key(|(_, (order, _))| *order)
                .map(|(entry, _)| entry.clone())
        {
            entries.remove(&oldest);
        }
        entries.insert(path, (seq, fingerprint));
    }

    pub(super) fn forget(&mut self, key: &(String, String)) {
        self.folders.remove(key);
        self.listed.remove(key);
    }

    #[cfg(test)]
    pub(super) fn listed_count(&self, connection: &str) -> usize {
        self.listed
            .iter()
            .filter(|((conn, _), _)| conn == connection)
            .map(|(_, entries)| entries.len())
            .sum()
    }

    pub(super) fn record_read(&mut self) {
        self.reads += 1;
    }

    #[cfg(test)]
    pub(super) fn reads(&self) -> u64 {
        self.reads
    }

    #[cfg(test)]
    pub(super) fn uses_events(&self, workspace_id: &str) -> bool {
        matches!(self.sources.get(workspace_id), Some(Source::Events { .. }))
    }

    /// Drops watches of closed connections and sources nobody watches.
    fn prune(&mut self, live: impl Fn(&str) -> bool) {
        self.folders.retain(|(connection, _), _| live(connection));
        self.listed.retain(|(connection, _), _| live(connection));
        let watched: BTreeSet<_> = self.folders.keys().map(|(_, ws)| ws.clone()).collect();
        let sources = self.sources.len();
        self.sources.retain(|ws, _| watched.contains(ws));
        if self.sources.len() != sources {
            self.epoch += 1;
        }
        self.dirty.retain(|ws, _| watched.contains(ws));
        self.pending.retain(|ws, _| watched.contains(ws));
        self.retries.retain(|ws, _| watched.contains(ws));
        if self.dirty.is_empty() {
            self.burst.end();
        }
    }

    fn queue_pending(&mut self, workspace: String, touched: Option<Touched>) {
        match (self.pending.get_mut(&workspace), touched) {
            (Some(None), _) => {}
            (Some(Some(existing)), Some(incoming)) => existing.merge(incoming),
            (_, touched) => {
                self.pending.insert(workspace, touched);
            }
        }
    }

    fn retry_later(&mut self, workspace: String, touched: Option<Touched>, now: i64, kind: &str) {
        let retry = self.retries.entry(workspace.clone()).or_default();
        retry.failed(now, kind);
        self.queue_pending(workspace, touched);
    }

    /// Ends the watches of a project that were set up to `generation`, returning
    /// the connections whose watches ended; the next [`Watches::prune`] drops
    /// what only they used.
    fn end_watches(&mut self, workspace_id: &str, generation: u64) -> Vec<String> {
        let mut ended = Vec::new();
        self.folders.retain(|(connection, ws), watch| {
            let keep = ws != workspace_id || watch.generation > generation;
            if !keep {
                ended.push(connection.clone());
            }
            keep
        });
        // A connection whose watch stays keeps what it listed: its next watch compares with it.
        self.listed
            .retain(|(connection, ws), _| ws != workspace_id || !ended.contains(connection));
        ended
    }

    fn touched_paths(&self, workspace_id: &str, touched: Option<&Touched>) -> Vec<String> {
        let mut paths = BTreeSet::new();
        for ((_, ws), watch) in &self.folders {
            if ws != workspace_id {
                continue;
            }
            for path in watch.fingerprints.keys() {
                if touched.is_none_or(|touched| touched.reaches(path)) {
                    paths.insert(path.clone());
                }
            }
        }
        paths.into_iter().collect()
    }

    /// Moves queued events into `dirty`; true when any arrived.
    fn drain_events(&mut self, now: i64) -> bool {
        let mut arrived = false;
        let mut failed = Vec::new();
        for (workspace, source) in &self.sources {
            let Source::Events { root, stream } = source else {
                continue;
            };
            loop {
                match stream.receiver.try_recv() {
                    Ok(Ok(event)) if !event.need_rescan() => {
                        arrived = true;
                        let entry = self.dirty.entry(workspace.clone());
                        let touched = entry.or_insert_with(|| Some(Touched::default()));
                        if let Some(touched) = touched {
                            for path in &event.paths {
                                touched.add(root, path);
                            }
                        }
                    }
                    Ok(_) => {
                        arrived = true;
                        self.dirty.insert(workspace.clone(), None);
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        failed.push(workspace.clone());
                        break;
                    }
                }
            }
        }
        for workspace in failed {
            self.sources.insert(workspace.clone(), Source::Polling);
            self.dirty.insert(workspace, None);
            arrived = true;
        }
        if arrived {
            self.burst.note(now);
        }
        arrived
    }

    /// Marks every folder of polling workspaces dirty once a second.
    fn poll(&mut self, now: i64) -> bool {
        if now < self.poll_due_ms {
            return false;
        }
        let polling = self
            .sources
            .iter()
            .filter(|(_, source)| matches!(source, Source::Polling))
            .map(|(workspace, _)| workspace.clone())
            .collect::<Vec<_>>();
        if polling.is_empty() {
            return false;
        }
        self.poll_due_ms = now.saturating_add(POLL_INTERVAL_MS);
        for workspace in polling {
            self.dirty.insert(workspace, None);
        }
        true
    }

    /// The burst to read now, once events stopped or ran long enough.
    fn take_settled(&mut self, now: i64, polled: bool) -> Dirty {
        let settled = self.burst.settled(now);
        if !(settled || polled) || self.dirty.is_empty() {
            return BTreeMap::new();
        }
        self.burst.end();
        self.epoch += 1;
        std::mem::take(&mut self.dirty)
    }
}

impl Core {
    /// When the tick must look at watched folders again. A workspace whose read runs kicks the
    /// tick when its job ends.
    pub(crate) fn project_watches_due(&self, next: &mut Next, now: i64) {
        if let Some(due) = self.project_watches.next_due_ms() {
            next.at_ms(now, due);
        }
        for workspace in self.project_watches.pending.keys() {
            if !self.background.accepts(&job_key(workspace)) {
                continue;
            }
            match self.project_watches.retries.get(workspace) {
                Some(retry) => retry.due(next, now),
                None => next.now(),
            }
        }
    }

    /// Starts background reads for folders that changed since the last call. Without events it
    /// does nothing.
    pub(crate) fn advance_project_tree(&mut self) -> Result<()> {
        let now = self.now_ms();
        let clients = &self.clients;
        let watches = &mut self.project_watches;
        watches.prune(|connection| clients.contains_key(connection));
        watches.drain_events(now);
        let polled = watches.poll(now);
        for (workspace, touched) in watches.take_settled(now, polled) {
            watches.queue_pending(workspace, touched);
        }
        let ready: Vec<_> = watches
            .pending
            .keys()
            .filter(|ws| {
                self.background.accepts(&job_key(ws))
                    && watches.retries.get(*ws).is_none_or(|r| r.is_due(now))
            })
            .cloned()
            .collect();
        for workspace_id in ready {
            let Some(touched) = self.project_watches.pending.remove(&workspace_id) else {
                continue;
            };
            self.start_project_watch_job(workspace_id, touched)?;
        }
        Ok(())
    }

    fn start_project_watch_job(
        &mut self,
        workspace_id: String,
        touched: Option<Touched>,
    ) -> Result<()> {
        let paths = self
            .project_watches
            .touched_paths(&workspace_id, touched.as_ref());
        if paths.is_empty() {
            return Ok(());
        }
        let Ok(workspace) = model::workspace(&self.store, &workspace_id) else {
            self.project_watches.end_watches(&workspace_id, u64::MAX);
            return Ok(());
        };
        let root = PathBuf::from(workspace.path);
        let started_at = self.project_watches.generation;
        let key = job_key(&workspace_id);
        let hooks = Arc::clone(&self.hooks);
        let (applied, read) = (workspace_id.clone(), touched.clone());
        self.background.run_alone(&key);
        let started = self.spawn_background(
            key,
            move || {
                hooks.before_disk_work(WATCH_WORK);
                read_folder_fingerprints(&root, &paths)
            },
            move |core, result| core.apply_folder_fingerprints(&applied, started_at, read, result),
        );
        if let Err(error) = started {
            let (now, kind) = (self.now_ms(), error.failure_kind());
            self.project_watches
                .retry_later(workspace_id, touched, now, &kind);
            return Err(error);
        }
        Ok(())
    }

    /// Tells what the job that read the folders of `touched` found. What a failed job was to
    /// read waits for the next one.
    pub(super) fn apply_folder_fingerprints(
        &mut self,
        workspace_id: &str,
        started_at: u64,
        touched: Option<Touched>,
        result: Result<Option<Fingerprints>>,
    ) -> Result<()> {
        let fingerprints = match result {
            Ok(Some(fingerprints)) => fingerprints,
            Ok(None) => {
                self.project_watches.retries.remove(workspace_id);
                for conn in self.project_watches.end_watches(workspace_id, started_at) {
                    self.notify_tree_changed(&conn, workspace_id.to_owned(), vec![String::new()])?;
                }
                return Ok(());
            }
            Err(error) => {
                let (now, kind) = (self.now_ms(), error.failure_kind());
                self.project_watches
                    .retry_later(workspace_id.to_owned(), touched, now, &kind);
                return Err(error);
            }
        };
        self.project_watches.retries.remove(workspace_id);
        self.project_watches.reads += fingerprints.len() as u64;
        let keys: Vec<_> = self
            .project_watches
            .folders
            .iter()
            .filter(|((conn, ws), w)| {
                ws == workspace_id && w.generation <= started_at && self.clients.contains_key(conn)
            })
            .map(|(key, _)| key.clone())
            .collect();
        for (connection, ws) in keys {
            let mut changed = Vec::new();
            if let Some(watch) = self
                .project_watches
                .folders
                .get_mut(&(connection.clone(), ws.clone()))
            {
                for (path, current) in &fingerprints {
                    if let Some(seen) = watch.fingerprints.get_mut(path)
                        && *current != *seen
                    {
                        *seen = *current;
                        changed.push(path.clone());
                    }
                }
            }
            self.notify_tree_changed(&connection, ws, changed)?;
        }
        Ok(())
    }

    fn notify_tree_changed(
        &self,
        connection: &str,
        workspace_id: String,
        paths: Vec<String>,
    ) -> Result<()> {
        if paths.is_empty() {
            return Ok(());
        }
        let payload = ProjectTreeChangedEvent {
            workspace_id,
            paths,
        };
        let event = serde_json::to_value(payload)
            .map_err(|_| errors::internal("Project change serialization failed"))?;
        if let Some(client) = self.clients.get(connection) {
            client
                .outbox
                .send(model::notification(event::PROJECT_TREE_CHANGED, event)?);
        }
        Ok(())
    }

    /// Records what [`prepare_watch`] made off the lock: the connection's folders and, when
    /// the workspace had no event source, the one just started. A workspace closed meanwhile
    /// is not found, and nothing is kept.
    pub(super) fn apply_project_watch(
        &mut self,
        key: (String, String),
        prepared: Prepared,
    ) -> Result<()> {
        if let Err(error) = model::workspace(&self.store, &key.1) {
            self.project_watches.listed.remove(&key);
            drop_off_lock(prepared.source);
            return Err(error);
        }
        let now = self.now_ms();
        let surplus = self
            .project_watches
            .adopt(&key.1, prepared.source, prepared.epoch, now);
        drop_off_lock(surplus);
        let mut fingerprints = BTreeMap::new();
        for (path, fingerprint) in prepared.fingerprints {
            self.project_watches.record_read();
            fingerprints.insert(path, fingerprint);
        }
        let mut listed = self.project_watches.listed.remove(&key);
        let previous = self.project_watches.folders.get(&key);
        let changed = fingerprints
            .iter()
            .filter_map(|(path, current)| {
                let seen = listed
                    .as_mut()
                    .and_then(|entries| entries.remove(path).map(|(_, fp)| fp))
                    .or_else(|| previous.and_then(|watch| watch.fingerprints.get(path).copied()))?;
                (seen != *current).then(|| path.clone())
            })
            .collect::<Vec<_>>();
        if let Some(remaining) = listed
            && !remaining.is_empty()
        {
            self.project_watches.listed.insert(key.clone(), remaining);
        }
        self.project_watches.generation += 1;
        let generation = self.project_watches.generation;
        let (connection, workspace_id) = key.clone();
        self.project_watches.folders.insert(
            key,
            Watch {
                generation,
                fingerprints,
            },
        );
        self.notify_tree_changed(&connection, workspace_id, changed)
    }
}

/// What the folders of a project hold now, or none when the project itself cannot be opened.
fn read_folder_fingerprints(root: &Path, paths: &[String]) -> Result<Option<Fingerprints>> {
    let Ok(project) = ProjectRoot::open(root) else {
        return Ok(None);
    };
    paths
        .iter()
        .map(|path| {
            Ok((
                path.clone(),
                project.fingerprint(path).map_err(project_error)?,
            ))
        })
        .collect::<Result<_>>()
        .map(Some)
}

/// Stops a watcher that is not kept on a thread of its own: dropping one can take
/// milliseconds, and this runs under the Core lock (ADR 0079).
fn drop_off_lock(source: Option<Source>) {
    if source.is_some() {
        thread::spawn(move || drop(source));
    }
}

/// Starts the event source of a workspace root; where no watcher can start, it is polled.
pub(super) type Starter = fn(&Path, Arc<tokio::sync::Notify>) -> Source;

fn start_source(root: &Path, kick: Arc<tokio::sync::Notify>) -> Source {
    match EventStream::follow(root, kick) {
        Some(stream) => Source::Events {
            root: root.to_owned(),
            stream,
        },
        None => Source::Polling,
    }
}

/// What a request takes off the lock, from [`Watches::plan`].
pub(super) struct Plan {
    pub(super) starter: Option<Starter>,
    pub(super) epoch: u64,
    pub(super) kick: Arc<tokio::sync::Notify>,
}

/// What a `project.tree.watch` request makes off the Core lock.
pub(super) struct Prepared {
    source: Option<Source>,
    pub(super) fingerprints: Vec<(String, Option<u64>)>,
    epoch: u64,
}

/// Checks the folders, starts the event source when the plan has a starter, then reads each
/// folder's first listing. The source goes live before the first listing is fingerprinted:
/// a change after that fingerprint is then always an event, never lost between the two.
pub(super) fn prepare_watch(root: &Path, paths: &[String], plan: Plan) -> Result<Prepared> {
    let project = ProjectRoot::open(root).map_err(errors::workspace_root)?;
    for path in paths {
        project.directory(path).map_err(project_error)?;
    }
    let source = plan.starter.map(|start| start(project.root(), plan.kick));
    let fingerprints = paths
        .iter()
        .map(|path| Ok((path.clone(), project.fingerprint(path)?)))
        .collect::<io::Result<_>>()
        .map_err(project_error)?;
    Ok(Prepared {
        source,
        fingerprints,
        epoch: plan.epoch,
    })
}

/// What file events touched in one workspace.
#[derive(Clone, Default)]
pub(super) struct Touched {
    /// Folders whose listing a change can alter: the folder that holds the
    /// changed path, and the path itself when it is a watched folder that
    /// appeared, vanished or was replaced.
    folders: BTreeSet<String>,
    /// The changed paths. The system reports a folder that was renamed or
    /// removed, not what was inside it, so folders below these are touched too.
    paths: BTreeSet<String>,
    /// Folders whose ignore file changed: it rules every folder below them.
    ignore_roots: BTreeSet<String>,
}

impl Touched {
    fn merge(&mut self, other: Self) {
        self.folders.extend(other.folders);
        self.paths.extend(other.paths);
        self.ignore_roots.extend(other.ignore_roots);
    }

    fn add(&mut self, root: &Path, path: &Path) {
        let Ok(relative) = path.strip_prefix(root) else {
            return;
        };
        if relative
            .components()
            .any(|part| is_save_temporary(part.as_os_str()))
        {
            return;
        }
        let names = relative
            .components()
            .map(|component| component.as_os_str().to_string_lossy())
            .collect::<Vec<_>>();
        if names.is_empty() {
            self.folders.insert(String::new());
            return;
        }
        self.folders.insert(names[..names.len() - 1].join("/"));
        let changed = names.join("/");
        if let Some(folder) = ignore_scope(&changed) {
            // The folder itself too: an exclude file is not among its entries.
            self.folders.insert(folder.to_owned());
            self.ignore_roots.insert(folder.to_owned());
        }
        self.folders.insert(changed.clone());
        self.paths.insert(changed);
    }

    fn reaches(&self, folder: &str) -> bool {
        self.folders.contains(folder)
            || self
                .ignore_roots
                .iter()
                .any(|root| root.is_empty() || is_below(folder, root))
            || self.paths.iter().any(|path| is_below(folder, path))
    }
}

/// The folder that the ignore file at `path` rules, when it is one.
fn ignore_scope(path: &str) -> Option<&str> {
    IGNORE_FILES.iter().find_map(|name| {
        let folder = path.strip_suffix(name)?;
        folder.strip_suffix('/').or(folder.is_empty().then_some(""))
    })
}

fn is_below(folder: &str, ancestor: &str) -> bool {
    folder
        .strip_prefix(ancestor)
        .is_some_and(|rest| rest.starts_with('/'))
}

#[cfg(test)]
mod tests {
    use super::{Source, Touched, Watches};
    use std::path::Path;

    fn reread(watches: &Watches) -> bool {
        watches.dirty.get("w").is_some_and(Option::is_none)
    }

    #[test]
    fn a_source_started_by_a_slower_request_is_dropped_and_the_workspace_read_again() {
        let mut watches = Watches::default();
        watches.adopt("w", Some(Source::Polling), 0, 0);
        assert!(watches.sources.contains_key("w"));
        assert!(!reread(&watches), "the first source needs no second read");
        // Two requests found no source and both started one: their listings may predate
        // the source that stays.
        let surplus = watches.adopt("w", Some(Source::Polling), 0, 5);
        assert!(surplus.is_some() && reread(&watches));
        assert!(watches.plan("w").starter.is_none());
    }

    #[test]
    fn a_source_dropped_while_a_request_listed_is_replaced_and_the_workspace_read_again() {
        let mut watches = Watches::default();
        watches.adopt("w", None, 0, 0);
        assert!(matches!(watches.sources.get("w"), Some(Source::Polling)));
        assert!(reread(&watches));
    }

    #[test]
    fn a_change_touches_its_parent_folder_itself_and_the_folders_below_it() {
        let mut touched = Touched::default();
        let root = Path::new("/w");
        touched.add(root, Path::new("/w/src/new.rs"));
        touched.add(root, Path::new("/w/top.rs"));
        touched.add(root, Path::new("/elsewhere/x"));
        touched.add(root, root);
        for reached in ["", "src", "src/new.rs", "top.rs", "src/new.rs/below"] {
            assert!(touched.reaches(reached), "{reached}");
        }
        // A sibling that merely shares a name prefix is not below the path.
        for untouched in ["other", "src/new.rsx", "tops.rs", "src/other"] {
            assert!(!touched.reaches(untouched), "{untouched}");
        }
    }
}
