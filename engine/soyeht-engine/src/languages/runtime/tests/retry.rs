//! A language server that cannot stay up is not started in a tight loop, and a missing
//! supervisor link is not its failure.

use super::*;
use soyeht_protocol::LspState;

/// Links a supervisor that makes every process it is asked for, each of which has already
/// exited, and counts them.
fn link_with_servers_that_exit_at_once(core: &mut Core) -> Spawns {
    let spawns = Spawns::default();
    let counted = Arc::clone(&spawns);
    core.link_supervisor(Box::new(Answering(move |request| {
        Ok(match request {
            Request::Spawn(spawn) => {
                let count = counted.fetch_add(1, Ordering::SeqCst);
                Response::Instance(Instance {
                    instance_id: format!("process-{count}"),
                    supervisor_id: "answering".into(),
                    spawn,
                    pid: 9,
                    closed: false,
                    exit_code: None,
                })
            }
            Request::Drain { from_seq, .. } => Response::Output(soyeht_ptyd::wire::Output {
                from_seq,
                next_seq: from_seq,
                end_seq: from_seq,
                bytes: String::new(),
                gap: None,
                exited: true,
            }),
            Request::Input { bytes, .. } => Response::Accepted {
                bytes: STANDARD.decode(bytes).map_or(0, |bytes| bytes.len()),
            },
            _ => Response::Ok,
        })
    })));
    spawns
}

/// A core with a trusted folder and an open file of the test's language, and no server yet.
fn core_with_an_open_file() -> (Core, std::path::PathBuf, EditorFile, String) {
    let (mut core, directory) = core_with_agent(&[]);
    trust(&mut core, &directory);
    let file = open_rust_file(&mut core, "open");
    let key = crate::languages::Service::key(&file.workspace_id, &file.language).unwrap();
    (core, directory, file, key)
}

fn run_ticks(core: &mut Core) {
    for _ in 0..50 {
        core.advance_language_servers();
        apply_until_idle(core);
    }
}

fn status(core: &Core, key: &str) -> (LspState, u32) {
    let server = language(&core.languages, key).unwrap();
    (server.state.clone(), server.generation)
}

#[test]
fn a_server_that_exits_at_once_is_started_again_with_a_growing_wait() {
    let (mut core, _directory, file, key) = core_with_an_open_file();
    let spawns = link_with_servers_that_exit_at_once(&mut core);
    let mut now = core.now_ms();
    core.track_language_file(&file);

    // One start, and one more at once: a single crash costs nothing. The third waits.
    run_ticks(&mut core);
    assert_eq!(spawns.load(Ordering::SeqCst), 2);
    assert_eq!(status(&core, &key), (LspState::Unavailable, 3));
    // Neither the editor nor a status request starts it before its time, and the tick is told
    // when that time is.
    core.track_language_file(&file);
    core.lsp_status(&json!({})).unwrap();
    run_ticks(&mut core);
    assert_eq!(spawns.load(Ordering::SeqCst), 2);
    assert_eq!(status(&core, &key), (LspState::Unavailable, 3));
    let mut next = crate::tick_due::Next::default();
    crate::languages::watching::due(&core, &mut next);
    assert_eq!(next.soonest(), Some(std::time::Duration::from_secs(1)));
    assert!(matches!(
        core.require_language_process(&key),
        Err(errors::Error::HarnessUnavailable(_))
    ));

    for (wait, started) in [(1_000, 3), (2_000, 4), (4_000, 5)] {
        now += wait - 1;
        core.clock = Arc::new(crate::ports::testing::FixedClock(now));
        run_ticks(&mut core);
        assert_eq!(spawns.load(Ordering::SeqCst), started - 1, "early: {wait}");
        now += 1;
        core.clock = Arc::new(crate::ports::testing::FixedClock(now));
        run_ticks(&mut core);
        assert_eq!(spawns.load(Ordering::SeqCst), started, "due: {wait}");
    }

    // A decision about the folder starts over: it starts at once, and once more.
    trust_changed(&mut core, &key);
    core.track_language_file(&file);
    run_ticks(&mut core);
    assert_eq!(spawns.load(Ordering::SeqCst), 7);
}

/// What `follow_language_trust` does to a server whose folder's trust changed.
fn trust_changed(core: &mut Core, key: &str) {
    language_mut(&mut core.languages, key)
        .unwrap()
        .trust_recorded = false;
    core.follow_language_trust(key, None).unwrap();
}

#[test]
fn with_no_supervisor_link_a_server_waits_and_is_not_counted_as_failing() {
    let (mut core, _directory, file, key) = core_with_an_open_file();
    core.lose_supervisor_link();
    for _ in 0..20 {
        core.track_language_file(&file);
        core.lsp_status(&json!({})).unwrap();
    }
    assert_eq!(status(&core, &key), (LspState::Starting, 1));
    assert!(matches!(
        core.require_language_process(&key),
        Err(errors::Error::PtydUnavailable(_))
    ));

    // The link that comes starts it under the generation it has: nothing was lost.
    let spawns = link_counting_spawns(&mut core, Vec::new(), false);
    core.reconcile_language_servers(&[]).unwrap();
    assert_eq!(spawns.load(Ordering::SeqCst), 1);
}

#[test]
fn a_write_made_with_no_supervisor_link_stays_pending() {
    let (mut core, _directory, key) = core_with_a_pending_write();
    core.lose_supervisor_link();
    core.send_language_value(&key, &soyeht_lsp::initialized())
        .unwrap();
    let server = language(&core.languages, &key).unwrap();
    assert_eq!(server.pending_writes.len(), 2);
    assert_ne!(server.state, LspState::Unavailable);
    assert!(server.instance_id.is_some());
}
