use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

fn core() -> (Core, std::path::PathBuf) {
    let directory = std::env::temp_dir().join(format!("soyeht-offload-{}", uuid::Uuid::new_v4()));
    (Core::open(&directory).unwrap(), directory)
}

#[test]
fn a_pooled_job_runs_without_the_lock_and_applies_on_a_later_tick() {
    let (core, directory) = core();
    let shared = Arc::new(Mutex::new(core));
    let (release, gate) = mpsc::channel::<()>();
    let applied = Arc::new(AtomicUsize::new(0));
    {
        let counter = Arc::clone(&applied);
        let mut core = shared.lock().unwrap();
        core.spawn_background(
            "test.slow:1".into(),
            move || {
                gate.recv_timeout(Duration::from_secs(30)).ok();
                Ok(7)
            },
            move |_, value| {
                assert_eq!(value.unwrap(), 7);
                counter.fetch_add(1, Ordering::SeqCst);
                Ok(())
            },
        )
        .unwrap();
        // The same key is not started twice while it runs.
        core.spawn_background("test.slow:1".into(), || Ok(0), |_, _| panic!("duplicate"))
            .unwrap();
    }
    // The worker is blocked, yet the lock is free and ticks proceed.
    for _ in 0..3 {
        let mut core = shared.try_lock().unwrap();
        core.apply_background();
        assert!(core.background.is_active("test.slow:1"));
    }
    release.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while applied.load(Ordering::SeqCst) == 0 {
        assert!(
            Instant::now() < deadline,
            "the finished job was never applied"
        );
        shared.lock().unwrap().apply_background();
        thread::sleep(Duration::from_millis(5));
    }
    assert!(!shared.lock().unwrap().background.is_active("test.slow:1"));
    drop(shared);
    std::fs::remove_dir_all(directory).unwrap();
}

#[tokio::test]
async fn a_job_that_ends_raises_the_tick_even_when_its_result_can_wait() {
    let (mut core, directory) = core();
    let kick = core.background.kicker();
    // Nothing asked for the result to be applied at once.
    core.spawn_background("test.quiet".into(), || Ok(1), |_, _| Ok(()))
        .unwrap();
    tokio::time::timeout(Duration::from_secs(30), kick.notified())
        .await
        .expect("the tick was not raised");
    drop(core);
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn a_port_still_serves_after_a_user_of_it_panicked() {
    let port = SharedPort::new(Box::new(5_i32));
    let panicking = port.clone();
    let crashed = thread::spawn(move || panicking.with(|_| -> Result<()> { panic!("user") }));
    assert!(crashed.join().is_err());
    assert_eq!(port.with(|value| Ok(*value)).unwrap(), 5);
}

#[test]
fn a_failed_job_waits_before_it_runs_again() {
    let (mut core, directory) = core();
    core.background = Background::inline();
    let runs = Arc::new(AtomicUsize::new(0));
    let failing = |core: &mut Core, runs: &Arc<AtomicUsize>| {
        let counter = Arc::clone(runs);
        core.spawn_background(
            "test.failing".into(),
            move || {
                counter.fetch_add(1, Ordering::SeqCst);
                Err::<(), _>(errors::internal("failed"))
            },
            |_, result| result,
        )
    };
    let failed = failing(&mut core, &runs);
    assert!(failed.is_err());
    core.background
        .settle("test.failing", &failed, Instant::now());
    assert!(failing(&mut core, &runs).is_ok());
    assert_eq!(runs.load(Ordering::SeqCst), 1);
    drop(core);
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn an_offload_answers_once_even_when_its_work_finishes_after_the_deadline() {
    let (mut core, directory) = core();
    let offload = Offload::new(
        "test work timed out",
        Duration::from_millis(1),
        || Ok(1),
        |_, result: Result<i32>| result.map(|value| Outcome::Reply(value.into())),
    );
    let (_, work, expire) = offload.into_parts();
    let late = work();
    let Err(errors::Error::Internal(message)) = expire(&mut core) else {
        panic!("the expired request did not report its timeout")
    };
    assert_eq!(message, "test work timed out");
    assert!(late(&mut core).is_err());
    drop(core);
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn work_posted_by_a_running_job_is_applied_in_order_and_does_not_end_the_jobs_key() {
    let (mut core, directory) = core();
    let (release, gate) = mpsc::channel::<()>();
    let order = Arc::new(Mutex::new(Vec::new()));
    let posts = core.posts();
    let (posted, ended) = (Arc::clone(&order), Arc::clone(&order));
    core.spawn_background(
        "test.posting:1".into(),
        move || {
            for number in 0..3 {
                let seen = Arc::clone(&posted);
                posts.post(format!("test.post:{number}"), move |_| {
                    seen.lock().unwrap().push(format!("post {number}"));
                    Ok(())
                });
            }
            gate.recv_timeout(Duration::from_secs(30)).ok();
            Ok(())
        },
        move |_, result| {
            result.unwrap();
            ended.lock().unwrap().push("result".to_owned());
            Ok(())
        },
    )
    .unwrap();
    // The posts are applied while the job still runs, and its key is still its own.
    for _ in 0..500 {
        core.apply_background();
        if order.lock().unwrap().len() == 3 {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(*order.lock().unwrap(), ["post 0", "post 1", "post 2"]);
    assert!(core.background.is_active("test.posting:1"));
    assert!(!core.background.is_active("test.post:0"));
    release.send(()).unwrap();
    for _ in 0..500 {
        core.apply_background();
        if order.lock().unwrap().len() == 4 {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        order.lock().unwrap().last().map(String::as_str),
        Some("result")
    );
    assert!(!core.background.is_active("test.posting:1"));
    drop(core);
    std::fs::remove_dir_all(directory).ok();
}

/// Many keys name one message or one connection, so a count for each would never stop growing.
#[test]
fn the_turns_of_a_key_are_counted_only_once_somebody_asked_for_them() {
    let mut background = Background::default();
    background.activate("test.unasked");
    background.deactivate("test.unasked");
    assert!(background.turned.is_empty());

    let before = background.turns("test.asked");
    background.activate("test.asked");
    let running = background.turns("test.asked");
    assert_ne!(running, before);
    background.deactivate("test.asked");
    assert_ne!(background.turns("test.asked"), running);
    assert_eq!(background.turned.len(), 1);
}
