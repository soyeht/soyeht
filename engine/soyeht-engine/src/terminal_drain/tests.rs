use super::*;
use crate::{ports::SupervisorPort, test_panes::insert_terminal_pane};
use soyeht_protocol::limits;
use soyeht_ptyd::wire::Output;
use std::{
    collections::VecDeque,
    fs,
    sync::Mutex,
    time::{Duration, Instant},
};
use uuid::Uuid;

/// A supervisor holding some output, and a record of what it was told to drop.
struct Holding {
    output: VecDeque<&'static str>,
    position: u64,
    acknowledged: Arc<Mutex<Vec<u64>>>,
    /// How many acknowledgements are refused before one is taken.
    refuse: Arc<Mutex<u32>>,
    /// How many reads it was asked for.
    drains: Arc<std::sync::atomic::AtomicU32>,
    /// How much output it holds in all, so a read that returns one chunk is short of it.
    total: u64,
}

impl SupervisorPort for Holding {
    fn request(&mut self, request: Request) -> soyeht_ptyd::Result<Response> {
        Ok(match request {
            Request::Drain { from_seq, .. } => {
                self.drains
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let text = self.output.pop_front().unwrap_or("");
                let next_seq = self.position + text.len() as u64;
                self.position = next_seq;
                Response::Output(Output {
                    from_seq,
                    next_seq,
                    end_seq: self.total.max(next_seq),
                    bytes: STANDARD.encode(text),
                    gap: None,
                    exited: false,
                })
            }
            Request::Ack { seq, .. } => {
                let mut refuse = self.refuse.lock().unwrap();
                if *refuse > 0 {
                    *refuse -= 1;
                    return Err(soyeht_ptyd::Error::Remote {
                        kind: "refused".into(),
                        message: "refused".into(),
                    });
                }
                self.acknowledged.lock().unwrap().push(seq);
                Response::Ok
            }
            _ => Response::Ok,
        })
    }

    fn supervisor_id(&self) -> &str {
        "holding"
    }

    fn supervisor_generation(&self) -> u32 {
        1
    }
}

type Fixture = (Core, Arc<Mutex<Vec<u64>>>, std::path::PathBuf, String);

fn core_with_output(recording: bool) -> Fixture {
    core_refusing(recording, 0)
}

fn core_refusing(recording: bool, refusals: u32) -> Fixture {
    let root = std::env::temp_dir().join(format!("soyeht-drain-{}", Uuid::new_v4()));
    fs::create_dir_all(&root).unwrap();
    let mut core = Core::open(&root).unwrap();
    let id = insert_terminal_pane(&mut core, &root, "shell", false);
    core.panes.get_mut(&id).unwrap().screen.recording = recording;
    let acknowledged = Arc::new(Mutex::new(Vec::new()));
    core.link_supervisor(Box::new(Holding {
        output: VecDeque::from(["hello", " world"]),
        position: 0,
        acknowledged: Arc::clone(&acknowledged),
        refuse: Arc::new(Mutex::new(refusals)),
        drains: Arc::default(),
        total: 11,
    }));
    (core, acknowledged, root, id)
}

/// Waits for `count` acknowledgements, and then for the flush job of pane `id` to be
/// applied: the supervisor sees the acknowledgement before the job that sent it ends, and
/// only an ended job lets the next flush start.
fn wait_for_acknowledgements(core: &mut Core, id: &str, seen: &Mutex<Vec<u64>>, count: usize) {
    apply_until(core, "the output was never acknowledged", |core| {
        seen.lock().unwrap().len() >= count && !core.background.is_active(&flush_job(id))
    });
}

/// Applies finished jobs until `done`.
fn apply_until(core: &mut Core, otherwise: &str, done: impl Fn(&mut Core) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done(core) {
        assert!(Instant::now() < deadline, "{otherwise}");
        core.apply_background();
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Starts a read of pane `id` and applies it, as the next ticks do.
fn drain_and_apply(core: &mut Core, id: &str) {
    core.drain_terminal(id).unwrap();
    apply_read(core, id);
}

/// Applies finished jobs until the read of pane `id` has been applied.
fn apply_read(core: &mut Core, id: &str) {
    apply_until(core, "the read was never applied", |core| {
        !core.background.is_active(&drain_job(id))
    });
}

#[test]
fn output_is_acknowledged_only_after_its_flush() {
    let (mut core, acknowledged, root, id) = core_with_output(true);

    // The supervisor records an acknowledgement under this lock, so holding it keeps the
    // flush job from finishing: the flush runs on its own thread and, left alone, could
    // acknowledge before the test looks.
    let held = acknowledged.lock().unwrap();
    drain_and_apply(&mut core, &id);

    // The tick wrote the output and went on: the supervisor still holds it.
    assert!(held.is_empty());
    assert_eq!(core.panes[&id].screen.next_offset(), 5);
    drop(held);
    wait_for_acknowledgements(&mut core, &id, &acknowledged, 1);
    assert_eq!(*acknowledged.lock().unwrap(), vec![5]);

    // Output that arrives later is flushed and acknowledged by the next job.
    drain_and_apply(&mut core, &id);
    wait_for_acknowledgements(&mut core, &id, &acknowledged, 2);
    assert_eq!(*acknowledged.lock().unwrap(), vec![5, 11]);
    crate::test_paths::remove_after(core, root);
}

/// A core whose supervisor holds no output and counts the reads it is asked for.
fn core_counting() -> (
    Core,
    std::path::PathBuf,
    String,
    Arc<std::sync::atomic::AtomicU32>,
) {
    let (mut core, _, root, id) = core_with_output(false);
    let drains = Arc::new(std::sync::atomic::AtomicU32::new(0));
    core.link_supervisor(Box::new(Holding {
        output: VecDeque::new(),
        position: 0,
        acknowledged: Arc::default(),
        refuse: Arc::default(),
        drains: Arc::clone(&drains),
        total: 0,
    }));
    (core, root, id, drains)
}

/// Runs `ticks` ticks of the terminal path, applying each read that starts.
fn tick_the_terminal_path(core: &mut Core, id: &str, ticks: usize) {
    for _ in 0..ticks {
        core.drain_panes().unwrap();
        apply_read(core, id);
    }
}

#[test]
fn with_the_supervisors_notices_an_idle_pane_makes_no_request_and_a_marked_one_makes_one() {
    let (mut core, root, id, drains) = core_counting();
    let reads = || drains.load(std::sync::atomic::Ordering::SeqCst);

    // Polling, as it always was: one request per tick.
    tick_the_terminal_path(&mut core, &id, 20);
    assert_eq!(reads(), 20);

    // Listening: a second of ticks asks nothing (the sweep of the second is spent first).
    core.watch.pretend_active();
    core.watch.sweep(std::iter::empty());
    let before = reads();
    tick_the_terminal_path(&mut core, &id, 100);
    assert_eq!(reads(), before, "an idle pane is not read");

    // A notice marks it: it is read once, and then left alone again.
    core.watch.pretend_notice("shell-instance", 0);
    tick_the_terminal_path(&mut core, &id, 100);
    assert_eq!(reads(), before + 1);
    assert!(!core.pane_marked(&id));
    crate::test_paths::remove_after(core, root);
}

#[test]
fn a_read_that_stops_short_is_repeated_by_the_next_woken_tick_until_the_burst_is_read() {
    let (mut core, acknowledged, root, id) = core_with_output(false);
    core.watch.pretend_active();
    core.watch.sweep(std::iter::empty());
    // The notice of the first chunk said 5; the supervisor holds 11 in all, and a read returns
    // one chunk at a time.
    core.watch.pretend_notice("shell-instance", 5);

    core.poll_woken().unwrap();
    apply_read(&mut core, &id);
    assert_eq!(core.panes[&id].screen.next_offset(), 5);
    assert!(
        core.pane_marked(&id),
        "the rest of the burst is still to read"
    );

    core.poll_woken().unwrap();
    apply_read(&mut core, &id);
    assert_eq!(core.panes[&id].screen.next_offset(), 11);
    assert!(!core.pane_marked(&id));
    wait_for_acknowledgements(&mut core, &id, &acknowledged, 1);
    assert_eq!(core.watch.missed(), 0);
    crate::test_paths::remove_after(core, root);
}

#[test]
fn the_sweep_reads_every_pane_once_a_second_and_a_quiet_one_is_no_miss() {
    let (mut core, root, id, drains) = core_counting();
    core.watch.pretend_active();

    tick_the_terminal_path(&mut core, &id, 50);

    // The first tick sweeps; the rest of the second reads nothing.
    assert_eq!(drains.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert_eq!(core.watch.missed(), 0);
    crate::test_paths::remove_after(core, root);
}

#[test]
fn closing_a_pane_releases_the_output_its_screen_held() {
    let (mut core, acknowledged, root, id) = core_with_output(true);
    drain_and_apply(&mut core, &id);
    wait_for_acknowledgements(&mut core, &id, &acknowledged, 1);
    assert_eq!(core.panes[&id].screen.held_bytes(), 5);

    core.panes.get_mut(&id).unwrap().stored.closed = true;
    core.finish_close(&id).unwrap();

    let screen = &core.panes[&id].screen;
    assert_eq!(screen.held_bytes(), 0);
    assert_eq!(screen.first_offset(), screen.next_offset());
    crate::test_paths::remove_after(core, root);
}

/// Output the disk has not taken fills the memory of the screen up to a bound: then the pane is
/// not read, the supervisor keeps the rest, and the pane goes on once the disk has caught up.
#[test]
fn a_pane_whose_memory_waits_for_the_disk_is_not_read_until_it_has_room() {
    let (mut core, root, id, drains) = core_counting();
    let reads = || drains.load(std::sync::atomic::Ordering::SeqCst);
    let screen = &mut core.panes.get_mut(&id).unwrap().screen;
    screen.recording = true;
    while screen.has_room() {
        screen
            .append_deferred(SharedRecord::Data {
                offset: screen.next_offset(),
                bytes: Arc::new(vec![b'x'; limits::TERMINAL_PAYLOAD_BYTES]),
            })
            .unwrap();
    }
    assert_eq!(screen.held_bytes(), limits::TAIL_BYTES);

    tick_the_terminal_path(&mut core, &id, 20);
    assert_eq!(reads(), 0, "it was read past the bound");

    terminal_writes::owe(&mut core, &id);
    apply_until(&mut core, "the output was never written", |core| {
        core.panes[&id].screen.has_room()
    });
    tick_the_terminal_path(&mut core, &id, 1);
    assert_eq!(reads(), 1);
    crate::test_paths::remove_after(core, root);
}

#[test]
fn output_nobody_records_is_acknowledged_at_once() {
    let (mut core, acknowledged, root, id) = core_with_output(false);

    drain_and_apply(&mut core, &id);

    // Nothing waits for the disk: the job only asks the supervisor.
    wait_for_acknowledgements(&mut core, &id, &acknowledged, 1);
    assert_eq!(*acknowledged.lock().unwrap(), vec![5]);
    crate::test_paths::remove_after(core, root);
}

#[test]
fn a_quiet_pane_is_not_acknowledged_every_tick() {
    let (mut core, acknowledged, root, id) = core_with_output(true);
    let deadline = Instant::now() + Duration::from_secs(30);
    while acknowledged.lock().unwrap().last() != Some(&11) {
        assert!(
            Instant::now() < deadline,
            "the output was never acknowledged"
        );
        core.drain_terminal(&id).unwrap();
        // The second read may come while the first is still being written: the tick starts its write.
        terminal_writes::advance(&mut core).unwrap();
        core.apply_background();
        std::thread::sleep(Duration::from_millis(2));
    }
    let before = acknowledged.lock().unwrap().len();

    for _ in 0..10 {
        core.drain_terminal(&id).unwrap();
        core.apply_background();
        std::thread::sleep(Duration::from_millis(2));
    }

    assert_eq!(acknowledged.lock().unwrap().len(), before);
    crate::test_paths::remove_after(core, root);
}

#[test]
fn a_refused_acknowledgement_is_owed_again_after_the_flush_succeeded() {
    let (mut core, acknowledged, root, id) = core_refusing(true, 1);
    core.drain_terminal(&id).unwrap();

    // The first acknowledgement is refused; the position is kept and asked again, once the
    // job has cooled down, without writing the output a second time.
    let deadline = Instant::now() + Duration::from_secs(30);
    while acknowledged.lock().unwrap().is_empty() {
        assert!(
            Instant::now() < deadline,
            "the output was never acknowledged"
        );
        core.apply_background();
        core.drain_terminal(&id).unwrap();
        std::thread::sleep(Duration::from_millis(20));
    }

    // The retry covers the output drained meanwhile too.
    assert!(acknowledged.lock().unwrap()[0] >= 5);
    assert_eq!(core.panes[&id].screen.next_offset(), 11);
    crate::test_paths::remove_after(core, root);
}

#[test]
fn a_read_for_a_process_that_was_replaced_meanwhile_is_dropped() {
    let (mut core, acknowledged, root, id) = core_with_output(true);
    core.drain_terminal(&id).unwrap();
    // The pane's process is replaced while the supervisor answers.
    core.panes.get_mut(&id).unwrap().stored.instance_id = Some("replacement".into());
    apply_read(&mut core, &id);

    // Nothing of the old process reached the screen, and nothing was acknowledged: the
    // supervisor still holds the output.
    assert_eq!(core.panes[&id].screen.next_offset(), 0);
    assert!(acknowledged.lock().unwrap().is_empty());
    crate::test_paths::remove_after(core, root);
}

#[test]
fn a_drain_that_finds_the_link_gone_drops_it() {
    let (mut core, _, root, id) = core_with_output(true);
    core.link_supervisor(Box::new(crate::ports::testing::FakeSupervisor::default()));

    // The fake has no answer for a drain: its transport failed.
    drain_and_apply(&mut core, &id);

    assert!(core.ptyd.is_none());
    crate::test_paths::remove_after(core, root);
}

/// What a burst writes while the flush before it runs is flushed when that one ends, though the
/// pane prints nothing more.
#[test]
fn output_written_during_a_flush_is_acknowledged_without_more_output() {
    let (mut core, acknowledged, root, id) = core_with_output(true);
    // The first flush job cannot end while this is held: it waits at its acknowledgement, inside
    // the supervisor, so nothing may ask the supervisor for anything until it is dropped.
    let held = acknowledged.lock().unwrap();
    drain_and_apply(&mut core, &id);
    apply_until(&mut core, "no flush ever ran", |core| {
        core.background.is_active(&flush_job(&id))
    });
    // The rest of the burst goes into the screen as a read would put it there.
    let screen = &mut core.panes.get_mut(&id).unwrap().screen;
    screen
        .append_deferred(SharedRecord::Data {
            offset: 5,
            bytes: Arc::new(b" world".to_vec()),
        })
        .unwrap();
    terminal_writes::owe(&mut core, &id);
    apply_until(&mut core, "the rest was never written", |core| {
        let screen = &mut core.panes.get_mut(&id).unwrap().screen;
        screen.next_offset() == 11 && !screen.recorder().unwrap().has_waiting()
    });
    drop(held);

    wait_for_acknowledgements(&mut core, &id, &acknowledged, 2);
    assert_eq!(*acknowledged.lock().unwrap(), vec![5, 11]);
    crate::test_paths::remove_after(core, root);
}

/// The answers of a supervisor whose process exited: every drain says so, as it does until
/// the process is closed, and the registry lists nothing.
fn exited() -> Supervisor {
    let output = |from_seq| {
        Ok(Response::Output(Output {
            from_seq,
            next_seq: from_seq,
            end_seq: from_seq,
            bytes: String::new(),
            gap: None,
            exited: true,
        }))
    };
    Supervisor::new(Box::new(crate::ports::testing::FakeSupervisor {
        responses: VecDeque::from([output(0), Ok(Response::Instances(Vec::new()))]),
        ..Default::default()
    }))
}

#[test]
fn a_dead_pane_that_is_still_open_does_not_wake_the_tick() {
    let drained = |look_up_exit| {
        let clock = Arc::new(crate::ports::SystemClock);
        let search = terminal_status::Service::default().search("pane", "instance", clock);
        drain(&exited(), "instance", 0, look_up_exit, search).unwrap()
    };
    // The pane already knows its process is dead: the read says it again, which is no news.
    let known = drained(false);
    assert!(known.read.output.exited);
    assert!(!has_news(&Ok(known)));

    // The first time it is news, and the exit status is looked up.
    let fresh = drained(true);
    assert!(has_news(&Ok(fresh)));
}

fn exited_instance(exit_code: i32) -> soyeht_ptyd::wire::Instance {
    soyeht_ptyd::wire::Instance {
        instance_id: "shell-instance".into(),
        supervisor_id: "scripted".into(),
        spawn: crate::test_panes::pty_spawn("key"),
        pid: 7,
        closed: false,
        exit_code: Some(exit_code),
    }
}

fn link_scripted_exit(core: &mut Core, outputs: Vec<Output>, exit_code: i32) {
    let queue = Arc::new(Mutex::new(VecDeque::from(outputs)));
    core.link_supervisor(Box::new(crate::test_panes::Answering(move |request| {
        Ok(match request {
            Request::Drain { from_seq, .. } => {
                let next = queue.lock().unwrap().pop_front().unwrap_or(Output {
                    from_seq,
                    next_seq: from_seq,
                    end_seq: from_seq,
                    bytes: String::new(),
                    gap: None,
                    exited: true,
                });
                Response::Output(next)
            }
            Request::List => Response::Instances(vec![exited_instance(exit_code)]),
            _ => Response::Ok,
        })
    })));
}

#[test]
fn a_pane_is_marked_exited_only_when_the_last_byte_was_read() {
    let (mut core, _, root, id) = core_with_output(false);
    link_scripted_exit(
        &mut core,
        vec![
            Output {
                from_seq: 0,
                next_seq: 5,
                end_seq: 11,
                bytes: STANDARD.encode("hello"),
                gap: None,
                exited: true,
            },
            Output {
                from_seq: 5,
                next_seq: 11,
                end_seq: 11,
                bytes: STANDARD.encode(" world"),
                gap: None,
                exited: true,
            },
        ],
        42,
    );

    drain_and_apply(&mut core, &id);
    assert_ne!(core.panes[&id].stored.pane.state, PaneState::Dead);
    assert_eq!(core.panes[&id].stored.pane.exit_code, None);

    drain_and_apply(&mut core, &id);
    let pane = &core.panes[&id].stored.pane;
    assert_eq!(pane.state, PaneState::Dead);
    assert_eq!(pane.phrase, "Shell exited");
    assert_eq!(pane.exit_code, Some(42));
    crate::test_paths::remove_after(core, root);
}

/// The end of a process that printed nothing since `at`.
fn silent_exit(at: u64) -> Output {
    Output {
        from_seq: at,
        next_seq: at,
        end_seq: at,
        bytes: String::new(),
        gap: None,
        exited: true,
    }
}

#[test]
fn an_exit_is_not_missed_with_no_bytes_or_a_gap() {
    // The last but one is a crash on Windows, whose code is shown unsigned.
    for (code, shown) in [(7, 7), (-1_073_741_510, 0xC000_013A), (-1, -1)] {
        let (mut core, _, root, id) = core_with_output(false);
        link_scripted_exit(&mut core, vec![silent_exit(0)], code);
        drain_and_apply(&mut core, &id);
        assert_eq!(core.panes[&id].stored.pane.state, PaneState::Dead);
        assert_eq!(core.panes[&id].stored.pane.exit_code, Some(shown));
        crate::test_paths::remove_after(core, root);
    }

    let (mut core, _, root, id) = core_with_output(false);
    link_scripted_exit(
        &mut core,
        vec![Output {
            from_seq: 100,
            next_seq: 100,
            end_seq: 100,
            bytes: String::new(),
            gap: Some(soyeht_ptyd::wire::Gap {
                from_seq: 0,
                to_seq: 100,
            }),
            exited: true,
        }],
        9,
    );
    drain_and_apply(&mut core, &id);
    assert_eq!(core.panes[&id].screen.next_offset(), 100);
    assert_eq!(core.panes[&id].stored.pane.state, PaneState::Dead);
    assert_eq!(core.panes[&id].stored.pane.exit_code, Some(9));
    crate::test_paths::remove_after(core, root);
}

#[test]
fn an_exit_is_not_missed_after_an_engine_restart() {
    let (mut core, root) = crate::test_panes::core_with_workspace("workspace");
    let id = insert_terminal_pane(&mut core, &root, "shell", false);
    let running = core.panes.get_mut(&id).unwrap();
    running.stored.pane.record = true;
    running.screen.recording = true;
    let stored = running.stored.clone();
    crate::ports::StorePort::mutate(&mut core.store, "test", &id, "seed", |change| {
        crate::panes::persist_new_pane(change, &stored, None)?;
        Ok((serde_json::json!({}), Vec::new()))
    })
    .unwrap();
    core.panes
        .get_mut(&id)
        .unwrap()
        .screen
        .append_data_flushed(0, b"hello".to_vec())
        .unwrap();
    drop(core);

    let mut core = Core::open(&root).unwrap();
    link_scripted_exit(&mut core, vec![silent_exit(5)], 13);
    core.adopt(&id, &exited_instance(13)).unwrap();
    drain_and_apply(&mut core, &id);
    assert_eq!(core.panes[&id].stored.pane.state, PaneState::Dead);
    assert_eq!(core.panes[&id].stored.pane.exit_code, Some(13));
    crate::test_paths::remove_after(core, root);
}

#[test]
fn an_exited_terminal_with_no_trailing_bytes_loses_its_harness_and_status_at_once() {
    let (mut core, _, root, id) = core_with_output(false);
    let pane = &mut core.panes.get_mut(&id).unwrap().stored.pane;
    pane.terminal_harness = Some(soyeht_protocol::TerminalHarness {
        id: "registry.opencode".into(),
        name: "OpenCode".into(),
        version: None,
    });
    pane.state = PaneState::Working;
    pane.source = soyeht_protocol::StateSource::Osc;
    pane.confidence = 0.9;
    link_scripted_exit(&mut core, vec![silent_exit(0)], 0);
    drain_and_apply(&mut core, &id);
    let pane = &core.panes[&id].stored.pane;
    assert_eq!(pane.state, PaneState::Dead);
    assert_eq!(pane.terminal_harness, None);
    assert_eq!(pane.source, soyeht_protocol::StateSource::None);
    assert_eq!(pane.confidence, 0.0);
    crate::test_paths::remove_after(core, root);
}

#[test]
fn a_link_lost_mid_drain_still_applies_exit_before_acknowledging() {
    let (mut core, _, root, id) = core_with_output(false);
    link_scripted_exit(
        &mut core,
        vec![Output {
            from_seq: 0,
            next_seq: 3,
            end_seq: 3,
            bytes: STANDARD.encode("bye"),
            gap: None,
            exited: true,
        }],
        42,
    );
    core.drain_terminal(&id).unwrap();
    core.lose_supervisor_link();
    apply_read(&mut core, &id);

    assert_eq!(core.panes[&id].screen.next_offset(), 3);
    assert_eq!(core.panes[&id].stored.pane.state, PaneState::Dead);
    assert_eq!(core.panes[&id].stored.pane.exit_code, Some(42));
    assert!(!core.background.accepts(&drain_job(&id)));
    crate::test_paths::remove_after(core, root);
}

#[test]
fn a_supervisor_gap_is_recorded_in_terminal_capture_before_post_gap_bytes() {
    let (mut core, _, root, id) = core_with_output(false);
    core.engine_build.wait().unwrap();
    let capture = core.prepare_terminal_capture(&id).unwrap();
    core.terminal_captures.insert(id.clone(), capture);
    link_scripted_exit(
        &mut core,
        vec![
            Output {
                from_seq: 0,
                next_seq: 6,
                end_seq: 6,
                bytes: STANDARD.encode("before"),
                gap: None,
                exited: false,
            },
            Output {
                from_seq: 106,
                next_seq: 111,
                end_seq: 111,
                bytes: STANDARD.encode("after"),
                gap: Some(soyeht_ptyd::wire::Gap {
                    from_seq: 6,
                    to_seq: 106,
                }),
                exited: false,
            },
        ],
        0,
    );
    drain_and_apply(&mut core, &id);
    drain_and_apply(&mut core, &id);
    let build = core.engine_build.ready().unwrap().unwrap();
    let obs_root = core.observation_root().unwrap();
    drop(core.terminal_captures.remove(&id));

    let rows = crate::test_panes::replay_rows(&obs_root, &id, build);
    assert_eq!(rows.len(), 3, "{rows:?}");
    assert!(matches!(
        &rows[1],
        soyeht_pane_state::RecordedRow::Gap(gap)
            if gap.dropped_bytes == Some(100) && gap.dropped_observations.is_none()
    ));
    let soyeht_pane_state::RecordedRow::Observation(after) = &rows[2] else {
        panic!("expected post-gap observation")
    };
    assert!(after.lines.iter().any(|line| line.contains("after")));
    assert!(after.lines.iter().all(|line| !line.contains("before")));
    crate::test_paths::remove_after(core, root);
}
