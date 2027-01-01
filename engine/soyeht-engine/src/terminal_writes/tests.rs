use super::*;
use crate::{hooks::Hooks, test_panes::insert_terminal_pane, test_paths::remove_after};
use soyeht_protocol::limits;
use soyeht_store::segments::{Log, SharedRecord};
use std::{
    path::PathBuf,
    sync::{Condvar, Mutex, MutexGuard},
};

mod agents;

const CHUNK: usize = limits::TERMINAL_PAYLOAD_BYTES;
/// Past the end of a segment file, so the write makes a new one.
const PAST_A_SEGMENT: u64 = (limits::SEGMENT_BYTES / CHUNK) as u64 + 2;

/// A disk that holds each write, or refuses it, for as long as the test says.
#[derive(Default)]
struct Disk {
    state: Mutex<DiskState>,
    changed: Condvar,
}

#[derive(Default)]
struct DiskState {
    holds: bool,
    refuses: bool,
    /// The panes whose write got here, in order.
    asked: Vec<String>,
}

impl Disk {
    fn set(&self, change: impl FnOnce(&mut DiskState)) {
        change(&mut self.state.lock().unwrap());
        self.changed.notify_all();
    }

    fn asked(&self) -> Vec<String> {
        self.state.lock().unwrap().asked.clone()
    }

    fn wait(&self, done: impl Fn(&DiskState) -> bool) -> MutexGuard<'_, DiskState> {
        let (state, waited) = self
            .changed
            .wait_timeout_while(
                self.state.lock().unwrap(),
                Duration::from_secs(30),
                |state| !done(state),
            )
            .unwrap();
        assert!(
            !waited.timed_out(),
            "the disk was never asked, or never let go"
        );
        state
    }
}

impl Hooks for Disk {
    fn before_segment_write(&self, pane: &str) -> Result<()> {
        self.set(|state| state.asked.push(pane.to_owned()));
        if self.wait(|state| !state.holds).refuses {
            return Err(errors::io(std::io::ErrorKind::StorageFull.into()));
        }
        Ok(())
    }
}

struct Rig {
    core: Core,
    disk: Arc<Disk>,
    root: PathBuf,
}

impl Rig {
    /// A core with a recorded terminal for each of `labels`, and a disk that holds their writes.
    fn new(labels: &[&str]) -> Self {
        let root = std::env::temp_dir().join(format!("soyeht-writes-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let disk = Arc::new(Disk::default());
        disk.set(|state| state.holds = true);
        let mut core = Core::open_with(&root, disk.clone()).unwrap();
        for label in labels {
            let id = insert_terminal_pane(&mut core, &root, label, false);
            core.panes.get_mut(&id).unwrap().screen.recording = true;
        }
        Self { core, disk, root }
    }

    /// The pane prints the chunks `numbers`, each of one byte repeated.
    fn print(&mut self, id: &str, numbers: std::ops::Range<u64>) {
        for n in numbers {
            let record = SharedRecord::Data {
                offset: n * CHUNK as u64,
                bytes: Arc::new(vec![n as u8; CHUNK]),
            };
            let screen = &mut self.core.panes.get_mut(id).unwrap().screen;
            screen.append_deferred(record).unwrap();
            owe(&mut self.core, id);
        }
    }

    /// Runs the ticks' part until `done`.
    fn run_until(&mut self, done: impl Fn(&mut Core) -> bool) {
        self.step_until(|core| advance(core).unwrap(), done);
    }

    fn step_until(&mut self, step: fn(&mut Core), done: impl Fn(&mut Core) -> bool) {
        let limit = Instant::now() + Duration::from_secs(30);
        while !done(&mut self.core) {
            assert!(Instant::now() < limit, "the writes never ended");
            self.core.apply_background();
            step(&mut self.core);
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

/// Checks that the files of the pane hold the chunks up to `count`, whole and in order, as an
/// engine that starts reads them.
fn assert_written(root: &std::path::Path, id: &str, count: u64) {
    let log = Log::open(&root.join("sessions").join(id)).unwrap();
    assert_eq!(log.next_offset(), count * CHUNK as u64);
    let written = log.read(0, log.next_offset(), usize::MAX).unwrap();
    assert_eq!(bytes_of(&written), expected(count));
}

fn expected(count: u64) -> Vec<u8> {
    (0..count).flat_map(|n| vec![n as u8; CHUNK]).collect()
}

fn bytes_of(records: &[soyeht_store::segments::Record]) -> Vec<u8> {
    let bytes = |record: &soyeht_store::segments::Record| match record {
        soyeht_store::segments::Record::Data { bytes, .. } => bytes.clone(),
        soyeht_store::segments::Record::Gap { .. } => panic!("a gap nobody made"),
    };
    records.iter().flat_map(bytes).collect()
}

fn all_written(core: &mut Core) -> bool {
    writes(core).owed.is_empty()
}

#[test]
fn output_that_waits_is_read_whole_and_reaches_the_files_in_order_across_a_rotation() {
    let mut rig = Rig::new(&["shell"]);
    rig.print("shell-pane", 0..1);
    drop(rig.disk.wait(|state| state.asked.len() == 1));
    // The first write is held: what the pane prints meanwhile waits for the next one.
    rig.print("shell-pane", 1..PAST_A_SEGMENT);
    rig.core.apply_background();
    let screen = &mut rig.core.panes.get_mut("shell-pane").unwrap().screen;
    let shown = screen.read(0, screen.next_offset(), usize::MAX).unwrap();
    assert_eq!(bytes_of(&shown), expected(PAST_A_SEGMENT));
    assert!(
        screen.take_durable().is_none(),
        "output that is not on the disk is not acknowledged"
    );

    rig.disk.set(|state| state.holds = false);
    rig.run_until(all_written);

    assert_eq!(rig.disk.asked().len(), 2, "one write takes all that waits");
    let screen = &mut rig.core.panes.get_mut("shell-pane").unwrap().screen;
    let durable = screen.take_durable().unwrap();
    assert_eq!(durable.through, screen.next_offset());
    assert_written(&rig.root, "shell-pane", PAST_A_SEGMENT);
    remove_after(rig.core, rig.root);
}

#[test]
fn a_write_the_disk_refused_is_made_again_and_nothing_is_lost_meanwhile() {
    let mut rig = Rig::new(&["shell"]);
    rig.disk.set(|state| {
        state.holds = false;
        state.refuses = true;
    });
    rig.print("shell-pane", 0..1);
    let job = write_job("shell-pane");
    rig.run_until(|core| !core.background.is_active(&job) && !core.background.accepts(&job));
    rig.print("shell-pane", 1..2);
    let screen = &mut rig.core.panes.get_mut("shell-pane").unwrap().screen;
    let shown = screen.read(0, screen.next_offset(), usize::MAX).unwrap();
    assert_eq!(bytes_of(&shown), expected(2), "the pane still shows it");
    assert!(screen.take_durable().is_none());

    rig.disk.set(|state| state.refuses = false);
    rig.run_until(all_written);
    assert_written(&rig.root, "shell-pane", 2);
    remove_after(rig.core, rig.root);
}

#[test]
fn one_write_is_on_its_way_at_a_time_and_every_pane_has_its_turn() {
    let mut rig = Rig::new(&["a", "b"]);
    rig.print("a-pane", 0..1);
    drop(rig.disk.wait(|state| state.asked.len() == 1));
    rig.print("b-pane", 0..1);
    rig.print("a-pane", 1..2);
    assert_eq!(rig.disk.asked(), ["a-pane"]);

    rig.disk.set(|state| state.holds = false);
    rig.run_until(all_written);
    assert_eq!(rig.disk.asked(), ["a-pane", "b-pane", "a-pane"]);
    remove_after(rig.core, rig.root);
}

#[test]
fn a_pane_that_closed_has_its_output_written_until_its_time_is_over() {
    let mut rig = Rig::new(&["a", "b"]);
    for id in ["a-pane", "b-pane"] {
        rig.print(id, 0..2);
        rig.core.panes.get_mut(id).unwrap().stored.closed = true;
        rig.core.finish_close(id).unwrap();
        assert_eq!(rig.core.panes[id].screen.held_bytes(), 0);
    }
    // The time of the second one is over while the disk still holds the first.
    writes(&mut rig.core).closed.get_mut("b-pane").unwrap().1 = Instant::now();
    advance(&mut rig.core).unwrap();
    assert_eq!(writes(&mut rig.core).owed.len(), 1);

    // It is let go of though another pane's turn found it with nothing left to write.
    rig.disk.set(|state| state.holds = false);
    rig.step_until(start_next, all_written);
    assert_eq!(writes(&mut rig.core).closed.len(), 1);
    advance(&mut rig.core).unwrap();
    assert!(writes(&mut rig.core).closed.is_empty());
    assert_written(&rig.root, "a-pane", 2);
    assert_written(&rig.root, "b-pane", 0);
    remove_after(rig.core, rig.root);
}

#[tokio::test(start_paused = true)]
async fn an_engine_that_stops_writes_what_waits_and_waits_no_longer_than_it_may() {
    let mut rig = Rig::new(&["shell"]);
    rig.print("shell-pane", 0..2);
    let core = Arc::new(Mutex::new(rig.core));
    // The clock is a pretended one: it moves on by itself while the disk stands still.
    finish_before_exit(&core).await;
    assert!(
        !core_lock::with(&core, "test", |core| Ok(all_written(core)))
            .await
            .unwrap()
    );

    rig.disk.set(|state| state.holds = false);
    tokio::time::resume();
    finish_before_exit(&core).await;
    assert!(
        core_lock::with(&core, "test", |core| Ok(all_written(core)))
            .await
            .unwrap()
    );
    assert_written(&rig.root, "shell-pane", 2);
    remove_after(core, rig.root);
}

/// A job that ends in every turn and starts again, which raises the signal every time.
fn end_in_every_turn(core: &mut Core, turned: Arc<tokio::sync::Notify>) -> Result<()> {
    turned.notify_one();
    core.posts().post("test.again".into(), move |core| {
        end_in_every_turn(core, turned)
    });
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn an_engine_that_stops_gives_up_on_time_while_other_jobs_keep_ending() {
    let mut rig = Rig::new(&["shell"]);
    rig.print("shell-pane", 0..1);
    let turned = Arc::new(tokio::sync::Notify::new());
    end_in_every_turn(&mut rig.core, Arc::clone(&turned)).unwrap();
    let core = Arc::new(Mutex::new(rig.core));
    // Every turn takes some of the pretended time.
    let clock = tokio::spawn(async move {
        loop {
            turned.notified().await;
            tokio::time::advance(Duration::from_millis(50)).await;
        }
    });
    let start = tokio::time::Instant::now();
    tokio::time::timeout(STOP_WAIT * 5, finish_before_exit(&core))
        .await
        .expect("it waited for as long as jobs ended");
    assert!(start.elapsed() < STOP_WAIT + Duration::from_millis(200));
    clock.abort();
    let written = core_lock::with(&core, "test", |core| Ok(all_written(core))).await;
    assert!(!written.unwrap());
    rig.disk.set(|state| state.holds = false);
    remove_after(core, rig.root);
}

#[test]
fn an_unwritable_pane_never_stalls_bounds_memory_and_recovers_with_a_gap() {
    let mut rig = Rig::new(&["blocker", "shell"]);
    rig.print("blocker-pane", 0..1);
    drop(rig.disk.wait(|state| state.asked.len() == 1));

    let session = rig.root.join("sessions/shell-pane");
    rig.core.panes.get_mut("shell-pane").unwrap().screen =
        crate::screen::Screen::in_memory(&session, true);
    let over_tail = (limits::TAIL_BYTES / CHUNK) as u64 + 4;
    for n in 0..over_tail {
        rig.print("shell-pane", n..n + 1);
        let screen = &mut rig.core.panes.get_mut("shell-pane").unwrap().screen;
        assert!(screen.has_room(), "unwritable pane stalled at chunk {n}");
        assert!(screen.held_bytes() <= limits::TAIL_BYTES);
        let durable = screen.take_durable().expect("unwritable pane blocked ack");
        assert!(!durable.pending());
        assert_eq!(durable.through, (n + 1) * CHUNK as u64);
    }

    rig.disk.set(|state| state.holds = false);
    rig.run_until(all_written);
    assert!(rig.core.panes["shell-pane"].screen.records());

    rig.print("shell-pane", over_tail..over_tail + 1);
    rig.run_until(all_written);

    let log = Log::open(&session).unwrap();
    let total = (over_tail + 1) * CHUNK as u64;
    assert_eq!(log.next_offset(), total);
    let records = log.read(0, total, usize::MAX).unwrap();
    assert!(matches!(
        records.first(),
        Some(soyeht_store::segments::Record::Gap { from: 0, to }) if *to > 0
    ));
    let tail_chunk = vec![over_tail as u8; CHUNK];
    assert!(matches!(
        records.last(),
        Some(soyeht_store::segments::Record::Data { bytes, .. }) if *bytes == tail_chunk
    ));
    remove_after(rig.core, rig.root);
}
