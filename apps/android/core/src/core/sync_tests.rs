//! Concurrency, epoch, and listener-notification tests for `Core`.

use super::{
    tests::{UNREACHABLE, agent_core_with, ask_permission, config_event, one_agent},
    *,
};
use std::{path::PathBuf, sync::atomic::AtomicUsize, time::Duration};

#[derive(Default)]
struct Counter(AtomicUsize);

impl Counter {
    fn take(&self) -> usize {
        self.0.swap(0, Ordering::AcqRel)
    }
}

impl Listener for Counter {
    fn changed(&self) {
        self.0.fetch_add(1, Ordering::AcqRel);
    }
}

#[test]
fn local_replica_updates_notify_the_listener() {
    let counter = Arc::new(Counter::default());
    let (core, _inbox) = agent_core_with(Arc::clone(&counter) as Arc<dyn Listener>);

    core.choose_option("a".to_owned(), "model".to_owned(), "m2".to_owned());
    assert_eq!(counter.take(), 1, "choose_option");

    lock(&core.replica).take(config_event(EventName::PaneConfigChanged, "model"));
    core.switch_harness("a".to_owned(), "registry.b".to_owned());
    assert_eq!(counter.take(), 1, "switch_harness");

    core.load_harnesses(false);
    assert_eq!(counter.take(), 1, "load_harnesses(false)");

    core.load_harnesses(true);
    assert_eq!(counter.take(), 1, "load_harnesses(true)");

    core.focus("a".to_owned());
    assert_eq!(counter.take(), 1, "focus");

    ask_permission(&core, "req");
    counter.take();
    core.answer_permission("a".to_owned(), "req".to_owned(), "allow".to_owned());
    assert_eq!(counter.take(), 1, "answer_permission");

    core.disconnect();
    assert_eq!(counter.take(), 1, "disconnect");
}

#[test]
fn connect_and_disconnect_hold_engine_across_epoch_and_replica_reset() {
    let counter = Arc::new(Counter::default());
    let (core, _inbox) = agent_core_with(Arc::clone(&counter) as Arc<dyn Listener>);

    for reconnect in [false, true] {
        let before = core.epoch.load(Ordering::Acquire);
        let guard = lock(&core.engine);
        let worker = Arc::clone(&core);
        let handle = std::thread::spawn(move || {
            if reconnect {
                worker.connect(UNREACHABLE.to_owned()).unwrap();
            } else {
                worker.disconnect();
            }
        });
        std::thread::sleep(Duration::from_millis(40));
        assert_eq!(
            core.epoch.load(Ordering::Acquire),
            before,
            "epoch moved while engine lock was held (reconnect={reconnect})"
        );
        drop(guard);
        handle.join().unwrap();
        assert!(core.epoch.load(Ordering::Acquire) > before);
        assert_eq!(lock(&core.engine).is_some(), reconnect);
    }
    core.disconnect();
}

#[test]
fn stale_epoch_exits_effects_without_notifying_or_resyncing() {
    let counter = Arc::new(Counter::default());
    let core = Core::new(Arc::clone(&counter) as Arc<dyn Listener>);
    let (engine, _inbox) = Engine::start(PathBuf::from("no-engine.sock"));
    let mut effects = lock(&core.replica).take(one_agent("idle"));
    effects.push(Effect::Resync);
    assert!(effects.iter().any(|effect| !effect.commands().is_empty()));

    let mine = core.epoch.load(Ordering::Acquire);
    core.epoch.fetch_add(1, Ordering::AcqRel);
    let kept = finish_effects(
        effects,
        mine,
        &core.epoch,
        &core.replica,
        &engine,
        core.listener.as_ref(),
    );
    assert!(!kept);
    assert_eq!(counter.take(), 0);
}

#[test]
fn focus_holds_engine_before_mutating_replica() {
    let counter = Arc::new(Counter::default());
    let (core, _inbox) = agent_core_with(Arc::clone(&counter) as Arc<dyn Listener>);
    let workspace = serde_json::json!({
        "workspaceId": "w", "name": "w", "path": "/work", "layout": {}
    });
    lock(&core.replica).take(Event::Connected(soyeht_client::Snapshot {
        workspaces: vec![serde_json::from_value(workspace).unwrap()],
        panes: vec![
            crate::conversation::tests::agent_pane("a", "idle"),
            crate::conversation::tests::agent_pane("b", "idle"),
        ],
        ..soyeht_client::Snapshot::default()
    }));
    let focused = || {
        lock(&core.replica)
            .state
            .focused_pane()
            .map(|pane| pane.pane_id.clone())
    };
    assert_eq!(focused().as_deref(), Some("a"));

    let guard = lock(&core.engine);
    let worker = Arc::clone(&core);
    let handle = std::thread::spawn(move || worker.focus("b".to_owned()));
    std::thread::sleep(Duration::from_millis(40));
    assert_eq!(
        focused().as_deref(),
        Some("a"),
        "focus mutated replica without holding engine"
    );
    drop(guard);
    handle.join().unwrap();
    assert_eq!(focused().as_deref(), Some("b"));
    assert_eq!(counter.take(), 1);
}
