//! The project panel follows disk changes from file events, and an idle
//! workspace costs the engine no folder reads.
//!
//! The event handling is tested through the channel the watcher feeds
//! (`Watches::inject_events`): the test makes the change on disk and sends the
//! event the operating system would, so ordering, coalescing and quiet periods
//! do not depend on how fast a loaded machine delivers file events. One test
//! at the end waits for real events.

use super::{
    project_paths::ProjectRoot,
    project_watch::{Plan, Source, WATCH_WORK, prepare_watch},
    test_fixture::EditorFixture,
    test_support::Gate,
};
use crate::{hooks::Hooks, offload::Background};
use notify::{
    Event, EventKind,
    event::{CreateKind, DataChange, Flag, ModifyKind, RemoveKind, RenameMode},
};
use serde_json::{Value, json};
use std::{
    fs,
    sync::{
        Arc,
        mpsc::{self, Sender},
    },
    thread,
    time::{Duration, Instant},
};

/// Simulated time per engine turn: past the quiet period, so a burst that has
/// arrived is read on the next turn.
const TURN_MS: i64 = 100;

fn changed(workspace_id: &str, paths: &[&str]) -> Vec<Value> {
    vec![json!({"jsonrpc":"2.0","method":"project.tree_changed",
        "params":{"workspaceId":workspace_id,"paths":paths}})]
}

const CREATED: EventKind = EventKind::Create(CreateKind::File);
const REMOVED: EventKind = EventKind::Remove(RemoveKind::File);
const RENAMED: EventKind = EventKind::Modify(ModifyKind::Name(RenameMode::Any));
const WRITTEN: EventKind = EventKind::Modify(ModifyKind::Data(DataChange::Content));

fn watch(fixture: &mut EditorFixture, paths: &[&str]) {
    let workspace_id = fixture.workspace_id.clone();
    fixture.call(
        "project.tree.watch",
        json!({"workspaceId":workspace_id,"paths":paths}),
    );
}

/// A fixture without file events: its workspace is polled.
async fn polling(paths: &[&str]) -> EditorFixture {
    let mut fixture = EditorFixture::new(&[("src/lib.rs", "lib\n")]).await;
    fixture.core.project_watches.force_polling = true;
    watch(&mut fixture, paths);
    fixture
}

/// A fixture whose workspace takes its file events from the test.
pub(super) struct Followed {
    pub(super) fixture: EditorFixture,
    pub(super) workspace_id: String,
    pub(super) events: Sender<notify::Result<Event>>,
}

impl Followed {
    pub(super) fn attach(mut fixture: EditorFixture) -> Self {
        let workspace_id = fixture.workspace_id.clone();
        let root = fixture.core.project_root(&workspace_id).unwrap();
        let events = fixture
            .core
            .project_watches
            .inject_events(&workspace_id, root.root());
        Self {
            fixture,
            workspace_id,
            events,
        }
    }

    /// A fixture with the default files, watching `paths`.
    async fn watching(paths: &[&str]) -> Self {
        let fixture = EditorFixture::new(&[("src/lib.rs", "lib\n"), ("README.md", "r\n")]).await;
        let mut followed = Self::attach(fixture);
        followed.watch(paths).await;
        followed
    }

    pub(super) async fn watch(&mut self, paths: &[&str]) {
        watch(&mut self.fixture, paths);
        self.fixture.notifications().await;
    }

    /// The system lost events and says only that something changed.
    fn rescan(&self) {
        let rescan = Event::new(EventKind::Other).set_flag(Flag::Rescan);
        self.events.send(Ok(rescan)).unwrap();
    }

    /// Sends one event for `relative` paths of the project, as the operating
    /// system reports them (under the canonical root).
    pub(super) fn emit(&self, kind: EventKind, relative: &[&str]) {
        let root = self
            .fixture
            .core
            .project_root(&self.workspace_id)
            .unwrap()
            .root()
            .to_owned();
        let mut event = Event::new(kind);
        for path in relative {
            event = event.add_path(root.join(path));
        }
        self.events.send(Ok(event)).unwrap();
    }

    /// One engine turn `advance_ms` of simulated time after the last one.
    fn step(&mut self, advance_ms: i64) {
        let now = self.fixture.core.now_ms() + advance_ms;
        self.fixture.at(now);
        self.fixture.core.advance_project_tree().unwrap();
    }

    /// Runs the turns that read what has been sent and returns what the
    /// connection was told: the first turn takes the events, the second comes
    /// after the quiet period.
    pub(super) async fn changes(&mut self) -> Vec<Value> {
        self.step(0);
        self.step(TURN_MS);
        self.fixture.notifications().await
    }
}

#[tokio::test]
async fn create_rename_and_delete_on_disk_are_reported_from_events() {
    let mut followed = Followed::watching(&["", "src"]).await;
    let workspace_id = followed.workspace_id.clone();
    assert!(
        followed
            .fixture
            .core
            .project_watches
            .uses_events(&workspace_id)
    );
    let src = followed.fixture.project().join("src");

    fs::write(src.join("new.rs"), "").unwrap();
    followed.emit(CREATED, &["src/new.rs"]);
    assert_eq!(followed.changes().await, changed(&workspace_id, &["src"]));

    // A rename reports both the old and the new path, as FSEvents does.
    fs::rename(src.join("new.rs"), src.join("renamed.rs")).unwrap();
    followed.emit(RENAMED, &["src/new.rs"]);
    followed.emit(RENAMED, &["src/renamed.rs"]);
    assert_eq!(followed.changes().await, changed(&workspace_id, &["src"]));

    fs::remove_file(src.join("renamed.rs")).unwrap();
    followed.emit(REMOVED, &["src/renamed.rs"]);
    assert_eq!(followed.changes().await, changed(&workspace_id, &["src"]));

    fs::create_dir(followed.fixture.project().join("docs")).unwrap();
    followed.emit(EventKind::Create(CreateKind::Folder), &["docs"]);
    assert_eq!(followed.changes().await, changed(&workspace_id, &[""]));
}

#[tokio::test]
async fn writing_a_file_in_place_leaves_every_listing_alone() {
    let mut followed = Followed::watching(&["", "src"]).await;
    let reads = followed.fixture.core.project_watches.reads();
    fs::write(followed.fixture.project().join("README.md"), "changed\n").unwrap();
    followed.emit(WRITTEN, &["README.md"]);
    assert!(followed.changes().await.is_empty());
    // The event cost one read of the folder that holds the file.
    assert_eq!(followed.fixture.core.project_watches.reads(), reads + 1);
}

#[tokio::test]
async fn editing_an_ignore_file_reports_the_watched_folders_at_or_below_it() {
    let fixture = EditorFixture::new(&[
        ("src/deep/x.rs", "x\n"),
        ("src2/y.rs", "y\n"),
        ("README.md", "r\n"),
    ])
    .await;
    let project = fixture.project();
    fs::write(project.join(".gitignore"), "").unwrap();
    fs::write(project.join(".ignore"), "").unwrap();
    fs::write(project.join("src/.gitignore"), "").unwrap();
    fs::create_dir_all(project.join(".git/info")).unwrap();
    fs::write(project.join(".git/info/exclude"), "").unwrap();
    let mut followed = Followed::attach(fixture);
    let workspace_id = followed.workspace_id.clone();
    let all = ["", "src", "src/deep", "src2"];
    followed.watch(&all).await;

    for root_ignore in [".gitignore", ".ignore", ".git/info/exclude"] {
        fs::write(project.join(root_ignore), "*.log\n").unwrap();
        followed.emit(WRITTEN, &[root_ignore]);
        assert_eq!(followed.changes().await, changed(&workspace_id, &all));
        assert!(followed.changes().await.is_empty());
    }

    fs::write(project.join("src/.gitignore"), "*.tmp\n").unwrap();
    followed.emit(WRITTEN, &["src/.gitignore"]);
    assert_eq!(
        followed.changes().await,
        changed(&workspace_id, &["src", "src/deep"])
    );
    assert!(followed.changes().await.is_empty());

    // The system may say only that something changed somewhere.
    fs::write(project.join(".gitignore"), "*.log\n*.tmp\n").unwrap();
    followed.rescan();
    assert_eq!(followed.changes().await, changed(&workspace_id, &all));

    let reads = followed.fixture.core.project_watches.reads();
    fs::write(project.join("README.md"), "edited\n").unwrap();
    followed.emit(WRITTEN, &["README.md"]);
    assert!(followed.changes().await.is_empty());
    assert_eq!(followed.fixture.core.project_watches.reads(), reads + 1);
}

#[tokio::test]
async fn a_burst_of_changes_becomes_one_notification() {
    let mut followed = Followed::watching(&["src"]).await;
    let workspace_id = followed.workspace_id.clone();
    for index in 0..50 {
        let name = format!("src/f{index}.rs");
        fs::write(followed.fixture.project().join(&name), "").unwrap();
        followed.emit(CREATED, &[&name]);
        // Each event comes inside the quiet period of the one before.
        followed.step(1);
    }
    assert!(followed.fixture.notifications().await.is_empty());
    assert_eq!(followed.changes().await, changed(&workspace_id, &["src"]));
    assert!(followed.changes().await.is_empty());
}

#[tokio::test]
async fn a_steady_stream_is_read_before_it_stops() {
    let mut followed = Followed::watching(&["src"]).await;
    let workspace_id = followed.workspace_id.clone();
    let mut told = Vec::new();
    // One event every 50 ms never leaves a quiet period of 75 ms.
    for index in 0..30 {
        let name = format!("src/s{index}.rs");
        fs::write(followed.fixture.project().join(&name), "").unwrap();
        followed.emit(CREATED, &[&name]);
        followed.step(50);
        told.extend(followed.fixture.notifications().await);
    }
    assert!(!told.is_empty());
    let expected = changed(&workspace_id, &["src"]).remove(0);
    assert!(told.iter().all(|sent| *sent == expected));
}

#[tokio::test]
async fn a_file_created_and_deleted_inside_one_burst_is_not_reported() {
    let mut followed = Followed::watching(&["src"]).await;
    fs::write(followed.fixture.project().join("src/tmp.rs"), "").unwrap();
    followed.emit(CREATED, &["src/tmp.rs"]);
    fs::remove_file(followed.fixture.project().join("src/tmp.rs")).unwrap();
    followed.emit(REMOVED, &["src/tmp.rs"]);
    // The listing is what it was, so nothing is sent.
    assert!(followed.changes().await.is_empty());
}

#[tokio::test]
async fn a_rescan_request_or_a_watcher_error_reads_every_watched_folder() {
    let mut followed = Followed::watching(&["", "src"]).await;
    let workspace_id = followed.workspace_id.clone();
    fs::write(followed.fixture.project().join("src/a.rs"), "").unwrap();
    fs::write(followed.fixture.project().join("b.rs"), "").unwrap();
    followed.rescan();
    assert_eq!(
        followed.changes().await,
        changed(&workspace_id, &["", "src"])
    );

    fs::write(followed.fixture.project().join("src/c.rs"), "").unwrap();
    fs::write(followed.fixture.project().join("d.rs"), "").unwrap();
    followed
        .events
        .send(Err(notify::Error::generic("kernel dropped events")))
        .unwrap();
    assert_eq!(
        followed.changes().await,
        changed(&workspace_id, &["", "src"])
    );
}

#[tokio::test]
async fn events_outside_the_workspace_read_nothing() {
    let mut followed = Followed::watching(&["", "src"]).await;
    let reads = followed.fixture.core.project_watches.reads();
    let elsewhere = Event::new(CREATED).add_path(followed.fixture.root.join("elsewhere.rs"));
    followed.events.send(Ok(elsewhere)).unwrap();
    assert!(followed.changes().await.is_empty());
    assert_eq!(followed.fixture.core.project_watches.reads(), reads);
}

#[tokio::test]
async fn a_lost_event_stream_falls_back_to_polling_and_catches_up() {
    let mut followed = Followed::watching(&["src"]).await;
    let workspace_id = followed.workspace_id.clone();
    fs::write(followed.fixture.project().join("src/missed.rs"), "").unwrap();
    // The watcher died: the sender is gone, so the receiver is disconnected.
    followed.events = mpsc::channel().0;
    assert_eq!(followed.changes().await, changed(&workspace_id, &["src"]));
    assert!(
        !followed
            .fixture
            .core
            .project_watches
            .uses_events(&workspace_id)
    );
}

#[tokio::test]
async fn removing_or_renaming_a_folder_reports_the_watched_folders_inside_it() {
    let fixture = EditorFixture::new(&[("a/deep/x.rs", "x\n"), ("keep/y.rs", "y\n")]).await;
    let mut followed = Followed::attach(fixture);
    let workspace_id = followed.workspace_id.clone();
    followed.watch(&["", "a", "a/deep", "keep"]).await;
    let project = followed.fixture.project();

    // The operating system reports the renamed folder, not what is inside it.
    fs::rename(project.join("a"), project.join("b")).unwrap();
    followed.emit(RENAMED, &["a"]);
    followed.emit(RENAMED, &["b"]);
    assert_eq!(
        followed.changes().await,
        changed(&workspace_id, &["", "a", "a/deep"])
    );
}

#[tokio::test]
async fn an_idle_workspace_costs_no_folder_reads() {
    let mut followed = Followed::watching(&["", "src"]).await;
    let reads = followed.fixture.core.project_watches.reads();
    for _ in 0..20 {
        followed.step(1_000);
    }
    assert_eq!(followed.fixture.core.project_watches.reads(), reads);
    assert!(followed.fixture.notifications().await.is_empty());
}

#[tokio::test]
async fn the_event_source_starts_before_the_first_listing_is_read() {
    let fixture = EditorFixture::new(&[("src/lib.rs", "lib\n")]).await;
    let root = fixture.project();
    let project = ProjectRoot::open(&root).unwrap();
    let before = project.fingerprint("src").unwrap();
    // A source that changes the folder while it starts: a listing read before the start
    // would miss the change, and no event would report it.
    let plan = Plan {
        starter: Some(|root, _| {
            fs::write(root.join("src/during_start.rs"), "").unwrap();
            Source::Polling
        }),
        epoch: 0,
        kick: Default::default(),
    };
    let prepared = prepare_watch(&root, &["src".to_owned()], plan).unwrap();
    assert_ne!(prepared.fingerprints[0].1, before);
    assert_eq!(
        prepared.fingerprints[0].1,
        project.fingerprint("src").unwrap()
    );
}

#[tokio::test]
async fn the_tick_is_due_when_a_burst_of_events_has_been_quiet_long_enough() {
    let mut followed = Followed::watching(&[""]).await;
    let due = |followed: &Followed| followed.fixture.core.project_watches.next_due_ms();
    assert_eq!(
        due(&followed),
        None,
        "events kick the tick; nothing is polled"
    );

    followed.emit(CREATED, &["src/new.rs"]);
    followed.step(0);
    let seen = followed.fixture.core.now_ms();
    assert_eq!(due(&followed), Some(seen + crate::file_events::QUIET_MS));

    // Read: the burst is over, and nothing is due again until the next event.
    followed.step(crate::file_events::QUIET_MS);
    assert_eq!(due(&followed), None);
}

#[tokio::test]
async fn a_workspace_with_no_event_source_is_due_every_second() {
    let mut fixture = polling(&[""]).await;
    fixture.notifications().await;
    let polled = fixture.core.now_ms();
    fixture.core.advance_project_tree().unwrap();
    let due = fixture.core.project_watches.next_due_ms().unwrap();
    assert!(
        due > polled && due <= polled + 1_000,
        "due {due}, polled {polled}"
    );
}

#[tokio::test]
async fn a_change_while_a_watch_lists_its_folders_is_not_lost_when_a_tick_consumed_it() {
    let mut followed = Followed::watching(&[""]).await;
    let workspace_id = followed.workspace_id.clone();
    let plan = followed.fixture.core.project_watches.plan(&workspace_id);
    assert!(plan.starter.is_none(), "the workspace has a live source");
    // The request lists its folder off the lock ...
    let root = followed.fixture.project();
    let prepared = prepare_watch(&root, &["src".to_owned()], plan).unwrap();
    // ... a file appears, the live source reports it and a tick consumes the burst before the
    // request is applied: the event reaches nobody and the listing is stale.
    fs::write(root.join("src/new.rs"), "").unwrap();
    followed.emit(CREATED, &["src/new.rs"]);
    followed.step(0);
    followed.step(TURN_MS);
    followed.fixture.notifications().await;
    let key = (followed.fixture.connection.clone(), workspace_id.clone());
    followed
        .fixture
        .core
        .apply_project_watch(key, prepared)
        .unwrap();
    let mut told = Vec::new();
    for _ in 0..5 {
        followed.step(TURN_MS);
        told.extend(followed.fixture.notifications().await);
    }
    assert_eq!(told, changed(&workspace_id, &["src"]));
}

#[tokio::test]
async fn a_workspace_closed_while_a_watch_lists_its_folders_is_not_found_and_keeps_nothing() {
    let mut fixture = EditorFixture::new(&[("src/lib.rs", "lib\n")]).await;
    let workspace_id = fixture.workspace_id.clone();
    let plan = fixture.core.project_watches.plan(&workspace_id);
    let prepared = prepare_watch(&fixture.project(), &["src".to_owned()], plan).unwrap();
    fixture.call(
        "workspace.close",
        json!({"workspaceId":workspace_id,"idempotencyKey":"close"}),
    );
    let key = (fixture.connection.clone(), workspace_id.clone());
    assert!(
        fixture
            .core
            .apply_project_watch(key.clone(), prepared)
            .is_err()
    );
    assert!(!fixture.core.project_watches.folders.contains_key(&key));
    assert!(!fixture.core.project_watches.uses_events(&workspace_id));
}

#[tokio::test]
async fn without_events_the_watched_folders_are_polled_once_a_second() {
    let mut fixture = polling(&["src"]).await;
    let workspace_id = fixture.workspace_id.clone();
    fixture.notifications().await;
    assert!(!fixture.core.project_watches.uses_events(&workspace_id));
    let start = fixture.core.now_ms();
    fixture.core.advance_project_tree().unwrap();
    let reads = fixture.core.project_watches.reads();
    fixture.at(start + 500);
    fixture.core.advance_project_tree().unwrap();
    assert_eq!(fixture.core.project_watches.reads(), reads);

    fs::write(fixture.project().join("src/new.rs"), "").unwrap();
    fixture.at(start + 1_000);
    fixture.core.advance_project_tree().unwrap();
    assert_eq!(
        fixture.notifications().await,
        changed(&workspace_id, &["src"])
    );
}

/// The one test that waits for the operating system: files created after
/// `project.tree.watch` returns are reported. Under load the system delivers
/// file events late, in batches, and sometimes only after a later write, so
/// the test keeps creating a file every few seconds and waits for the report
/// itself, with a deadline far past any load instead of a fixed time.
#[tokio::test]
async fn real_file_events_reach_the_engine() {
    let mut fixture = EditorFixture::new(&[("src/lib.rs", "lib\n")]).await;
    let workspace_id = fixture.workspace_id.clone();
    watch(&mut fixture, &["src"]);
    assert!(fixture.core.project_watches.uses_events(&workspace_id));

    let deadline = Instant::now() + Duration::from_secs(300);
    let mut created = 0;
    let mut next_file = Instant::now();
    let mut told = Vec::new();
    while told.is_empty() && Instant::now() < deadline {
        if Instant::now() >= next_file {
            fs::write(fixture.project().join(format!("src/new{created}.rs")), "").unwrap();
            created += 1;
            next_file += Duration::from_secs(3);
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
        let now = fixture.core.now_ms() + TURN_MS;
        fixture.at(now);
        fixture.core.advance_project_tree().unwrap();
        told = fixture.notifications().await;
    }
    assert_eq!(told, changed(&workspace_id, &["src"]));
}

struct WatchGate(Arc<Gate>);

impl Hooks for WatchGate {
    fn before_disk_work(&self, work: &str) {
        if work == WATCH_WORK {
            self.0.pass();
        }
    }
}

impl Followed {
    /// Watches `src` with every read of the folders held at the gate.
    async fn gated() -> (Self, Arc<Gate>) {
        let mut followed = Self::watching(&["src"]).await;
        let gate = Arc::new(Gate::default());
        gate.arm();
        followed.fixture.core.hooks = Arc::new(WatchGate(Arc::clone(&gate)));
        followed.fixture.core.background = Background::default();
        (followed, gate)
    }

    /// Makes a file on the disk, with its event.
    fn create(&self, relative: &str) {
        fs::write(self.fixture.project().join(relative), "").unwrap();
        self.emit(CREATED, &[relative]);
    }

    /// Takes the events, and reads the folders once they are quiet.
    fn settle(&mut self) {
        self.step(0);
        self.step(TURN_MS);
    }
}

fn wait_for_background(followed: &mut Followed, predicate: impl Fn(&Followed) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(2);
    while !predicate(followed) {
        assert!(Instant::now() < deadline, "background watch job timed out");
        followed.fixture.core.apply_background();
        thread::sleep(Duration::from_millis(5));
    }
}

async fn told_by_the_end_of_the_job(followed: &mut Followed) -> Vec<Value> {
    wait_for_background(followed, |f| {
        f.fixture.core.background.alone_jobs().next().is_none()
    });
    followed.fixture.notifications().await
}

#[tokio::test]
async fn watched_folder_reads_run_off_lock_one_at_a_time_and_queue_new_changes() {
    let (mut followed, gate) = Followed::gated().await;
    let workspace_id = followed.workspace_id.clone();

    followed.create("src/first.rs");
    {
        let _held = soyeht_process::forbid("Core");
        followed.settle();
    }
    gate.wait_for_visitors(1);

    // A change arriving while the job runs starts no second job yet.
    followed.create("src/second.rs");
    followed.settle();
    assert_eq!(gate.visitors(), 1);

    gate.release();
    let reads_before = followed.fixture.core.project_watches.reads();
    wait_for_background(&mut followed, |f| {
        f.fixture.core.project_watches.reads() > reads_before
    });
    assert_eq!(
        followed.fixture.notifications().await,
        changed(&workspace_id, &["src"])
    );

    // The queued change runs in one follow-up job on the next turn.
    fs::write(followed.fixture.project().join("src/third.rs"), "").unwrap();
    let reads_after_first = followed.fixture.core.project_watches.reads();
    followed.step(0);
    wait_for_background(&mut followed, |f| {
        f.fixture.core.project_watches.reads() > reads_after_first
    });
    assert_eq!(gate.visitors(), 2);
    assert_eq!(
        followed.fixture.notifications().await,
        changed(&workspace_id, &["src"])
    );
}

#[tokio::test]
async fn an_ended_or_replaced_watch_publishes_nothing_stale_from_an_in_flight_job() {
    let (mut followed, gate) = Followed::gated().await;

    // Ending a watch while its job runs publishes nothing.
    followed.create("src/a.rs");
    followed.settle();
    gate.wait_for_visitors(1);
    followed.watch(&[]).await;
    gate.release();
    assert!(told_by_the_end_of_the_job(&mut followed).await.is_empty());

    // Replacing a watch while its job runs publishes nothing stale from the older job.
    followed.watch(&["src"]).await;
    gate.hold_again();
    followed.create("src/b.rs");
    followed.settle();
    gate.wait_for_visitors(2);
    fs::write(followed.fixture.project().join("src/c.rs"), "").unwrap();
    followed.watch(&["src"]).await;
    fs::remove_file(followed.fixture.project().join("src/c.rs")).unwrap();
    gate.release();
    assert!(told_by_the_end_of_the_job(&mut followed).await.is_empty());
}

fn watch_due(followed: &Followed) -> Option<Duration> {
    let mut next = crate::tick_due::Next::default();
    let core = &followed.fixture.core;
    core.project_watches_due(&mut next, core.now_ms());
    next.soonest()
}

#[tokio::test]
async fn a_failed_read_is_made_again_and_a_lost_project_ends_only_the_watches_of_its_job() {
    let mut followed = Followed::watching(&["src"]).await;
    let workspace_id = followed.workspace_id.clone();
    let apply = |followed: &mut Followed, started_at, result| {
        let core = &mut followed.fixture.core;
        core.apply_folder_fingerprints(&workspace_id, started_at, None, result)
    };

    fs::write(followed.fixture.project().join("src/a.rs"), "").unwrap();
    let fail = || Err(crate::errors::internal("the disk did not answer"));
    assert!(apply(&mut followed, u64::MAX, fail()).is_err());
    assert_eq!(watch_due(&followed), Some(Duration::from_millis(500)));
    let reads = followed.fixture.core.project_watches.reads();
    assert!(followed.changes().await.is_empty());
    assert_eq!(followed.fixture.core.project_watches.reads(), reads);

    // Repeated failures back off further instead of retrying on every tick.
    assert!(apply(&mut followed, u64::MAX, fail()).is_err());
    assert_eq!(watch_due(&followed), Some(Duration::from_millis(1_000)));
    followed.step(500);
    assert_eq!(followed.fixture.core.project_watches.reads(), reads);
    followed.step(500);
    assert_eq!(
        followed.fixture.notifications().await,
        changed(&workspace_id, &["src"])
    );
    assert_eq!(watch_due(&followed), None);

    // A successful read resets the backoff for the next failure.
    assert!(apply(&mut followed, u64::MAX, fail()).is_err());
    assert_eq!(watch_due(&followed), Some(Duration::from_millis(500)));
    followed.step(500);
    assert!(followed.fixture.notifications().await.is_empty());

    apply(&mut followed, 0, Ok(None)).unwrap();
    assert!(followed.fixture.notifications().await.is_empty());
    followed.create("src/b.rs");
    assert_eq!(followed.changes().await, changed(&workspace_id, &["src"]));

    followed.emit(CREATED, &["src/b.rs"]);
    followed.step(0);
    apply(&mut followed, u64::MAX, Ok(None)).unwrap();
    assert_eq!(
        followed.fixture.notifications().await,
        changed(&workspace_id, &[""])
    );
    followed.step(TURN_MS);
    let watches = &followed.fixture.core.project_watches;
    assert_eq!(
        watches.next_due_ms(),
        None,
        "the tick has nothing to wait for"
    );
}

#[tokio::test]
async fn replacing_a_watch_reports_already_watched_folders_that_changed() {
    let fixture = EditorFixture::new(&[("src/lib.rs", "lib\n"), ("lib/a.rs", "a\n")]).await;
    let mut followed = Followed::attach(fixture);
    let workspace_id = followed.workspace_id.clone();
    followed.watch(&["", "src"]).await;

    followed.create("src/new.rs");
    followed.step(0);
    watch(&mut followed.fixture, &["", "lib", "src"]);
    assert_eq!(
        followed.fixture.notifications().await,
        changed(&workspace_id, &["src"])
    );
    assert!(followed.changes().await.is_empty());
}

#[tokio::test]
async fn a_change_between_list_and_watch_is_reported_when_the_watch_starts() {
    let fixture = EditorFixture::new(&[("src/lib.rs", "lib\n"), ("lib/a.rs", "a\n")]).await;
    let mut followed = Followed::attach(fixture);
    let workspace_id = followed.workspace_id.clone();

    // First watch: list root and src, then create a file in src before watch arrives.
    for path in ["", "src"] {
        followed.fixture.call(
            "project.tree.list",
            json!({"workspaceId":workspace_id,"path":path}),
        );
    }
    fs::write(followed.fixture.project().join("src/new.rs"), "").unwrap();
    watch(&mut followed.fixture, &["", "src"]);
    assert_eq!(
        followed.fixture.notifications().await,
        changed(&workspace_id, &["src"])
    );

    // Expanding a new folder while already watching others: change between list and watch.
    followed.fixture.call(
        "project.tree.list",
        json!({"workspaceId":workspace_id,"path":"lib"}),
    );
    fs::write(followed.fixture.project().join("lib/b.rs"), "").unwrap();
    watch(&mut followed.fixture, &["", "src", "lib"]);
    assert_eq!(
        followed.fixture.notifications().await,
        changed(&workspace_id, &["lib"])
    );
    assert!(followed.changes().await.is_empty());

    // Remembered listings stay bounded and are forgotten when the connection closes.
    let connection = followed.fixture.connection.clone();
    let limit = soyeht_protocol::limits::PROJECT_TREE_WATCHES;
    for index in 0..=limit {
        followed.fixture.core.project_watches.record_listed(
            (connection.clone(), workspace_id.clone()),
            format!("d{index}"),
            Some(index as u64),
        );
    }
    assert_eq!(
        followed
            .fixture
            .core
            .project_watches
            .listed_count(&connection),
        limit
    );
    followed.fixture.core.clients.remove(&connection);
    followed.step(0);
    assert_eq!(
        followed
            .fixture
            .core
            .project_watches
            .listed_count(&connection),
        0
    );
}
