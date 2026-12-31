//! The OpenCode meter follows the provider of the pane in use: when it is read, and what it
//! shows after the pane moves to another provider.

use super::{
    Service,
    tests::{ScriptedHost, usage_answer},
};
use soyeht_protocol::{UsageProvider, UsageState};
use soyeht_usage::{
    ReadHints,
    host::{LocalUsage, LocalUsageRead},
};
use std::{sync::Arc, time::Duration};

fn host() -> Arc<ScriptedHost> {
    let host = // Codex reads its usage whenever it is asked, so that it never falls due early.
    Arc::new(ScriptedHost::new((0..16).map(|_| usage_answer(10)).collect()));
    host.record_opencode(activity(10));
    host
}

fn activity(tokens: u64) -> LocalUsageRead {
    LocalUsageRead::Totals(LocalUsage {
        tokens,
        cost_usd: 0.0,
    })
}

fn asked(host: &ScriptedHost) -> Vec<Option<String>> {
    host.opencode_asked.lock().unwrap().clone()
}

fn pane_uses(model: &str) -> ReadHints {
    ReadHints {
        opencode_model: Some(model.to_owned()),
    }
}

/// One background pass at `now_sec`: the providers it read, if it read any.
fn pass(service: &mut Service, now_sec: u64, hints: ReadHints) -> Option<Vec<UsageProvider>> {
    let prepared = service.prepare_automatic(now_sec, "then", hints)?;
    let providers = prepared.providers().to_vec();
    service.commit(prepared.read());
    Some(providers)
}

#[test]
fn a_pane_that_moves_opencode_to_another_provider_is_read_ahead_of_the_interval() {
    let host = host();
    let mut service = Service::restore(Vec::new(), host.clone(), true);
    assert_eq!(
        pass(&mut service, 1_000, ReadHints::default())
            .unwrap()
            .len(),
        4
    );
    assert_eq!(asked(&host), [None]);

    let moved = pane_uses("opencode-go/glm-5.3-flash");
    // Not hurried past the limit of a click, and not read again while nothing changed.
    assert_eq!(pass(&mut service, 1_010, moved.clone()), None);
    assert_eq!(pass(&mut service, 1_100, ReadHints::default()), None);
    assert_eq!(
        pass(&mut service, 1_100, moved.clone()),
        Some(vec![UsageProvider::Opencode])
    );
    assert_eq!(asked(&host), [None, Some("opencode-go".to_owned())]);

    // Another model of the same provider follows nothing new; closing the pane does.
    let sibling = pass(&mut service, 1_200, pane_uses("opencode-go/glm-5.3"));
    assert_eq!(sibling, None);
    assert_eq!(
        pass(&mut service, 1_200, ReadHints::default()),
        Some(vec![UsageProvider::Opencode])
    );
}

#[test]
fn a_provider_that_has_not_been_read_yet_is_read_by_the_ordinary_schedule() {
    let host = host();
    let mut service = Service::restore(Vec::new(), host.clone(), true);
    let first = pass(&mut service, 1_000, pane_uses("openai/gpt-5")).unwrap();
    assert!(first.contains(&UsageProvider::Opencode));
    assert_eq!(asked(&host), [Some("openai".to_owned())]);
}

#[test]
fn a_failed_read_of_the_new_provider_does_not_keep_the_old_providers_reading() {
    let host = host();
    let mut service = Service::restore(Vec::new(), host.clone(), true);
    pass(&mut service, 1_000, pane_uses("openai/gpt-5")).unwrap();
    let before = service.shown(&UsageProvider::Opencode, 1_000);
    assert_eq!(before.state, UsageState::Ok);

    host.record_opencode(LocalUsageRead::NoHistory);
    pass(&mut service, 1_100, pane_uses("anthropic/claude")).unwrap();
    let after = service.shown(&UsageProvider::Opencode, 1_100);
    assert_eq!(after.state, UsageState::Unavailable);
    assert_eq!(after.activity, None);

    // Without a change the first failure after a good reading is still not shown.
    host.record_opencode(activity(5));
    pass(&mut service, 1_500, pane_uses("anthropic/claude")).unwrap();
    host.record_opencode(LocalUsageRead::NoHistory);
    pass(&mut service, 1_900, pane_uses("anthropic/claude")).unwrap();
    assert_eq!(
        service.shown(&UsageProvider::Opencode, 1_900).state,
        UsageState::Ok
    );
}

#[test]
fn a_refused_read_of_the_new_provider_does_not_bring_back_the_old_providers_reading() {
    let host = host();
    let mut service = Service::restore(Vec::new(), host.clone(), true);
    pass(&mut service, 1_000, pane_uses("openai/gpt-5")).unwrap();
    let moved = pane_uses("anthropic/claude");
    let prepared = service.prepare_automatic(1_100, "then", moved.clone());
    let before = service.before();
    service.commit(prepared.unwrap().read());
    service.put_back(before);

    host.record_opencode(LocalUsageRead::NoHistory);
    let read = pass(&mut service, 1_500, moved).unwrap();
    assert!(read.contains(&UsageProvider::Opencode));
    let after = service.shown(&UsageProvider::Opencode, 1_500);
    assert_eq!(after.state, UsageState::Unavailable);
    assert_eq!(after.activity, None);
}

#[tokio::test]
async fn the_schedule_is_woken_and_not_otherwise() {
    let service = Service::restore(Vec::new(), host(), true);
    let woken = service.woken();
    let quiet = tokio::time::timeout(Duration::from_millis(50), woken.notified()).await;
    assert!(quiet.is_err());
    service.wake();
    let signalled = tokio::time::timeout(Duration::from_secs(5), woken.notified()).await;
    assert!(signalled.is_ok());
}

#[test]
fn an_abandoned_batch_records_nothing_so_the_next_refresh_still_follows_the_change() {
    let host = host();
    let mut service = Service::restore(Vec::new(), host.clone(), true);
    pass(&mut service, 1_000, ReadHints::default()).unwrap();

    // A batch is prepared after the provider changed, and never produces a batch.
    let moved = pane_uses("opencode-go/glm-5.3-flash");
    let prepared = service
        .prepare_automatic(1_100, "then", moved.clone())
        .unwrap();
    let providers = prepared.providers().to_vec();
    assert_eq!(providers, [UsageProvider::Opencode]);
    service.abandon(&providers);

    // The change was not consumed: the next pass reads the new provider, and a failed read of it
    // is not hidden behind the old provider's reading.
    host.record_opencode(LocalUsageRead::NoHistory);
    assert_eq!(pass(&mut service, 1_100, moved), Some(providers));
    assert_eq!(asked(&host), [None, Some("opencode-go".to_owned())]);
    let after = service.shown(&UsageProvider::Opencode, 1_100);
    assert_eq!(after.state, UsageState::Unavailable);
}

fn open_core(host: Arc<ScriptedHost>, now: i64) -> (crate::core::Core, std::path::PathBuf) {
    let directory = std::env::temp_dir().join(format!("sn-usage-follow-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&directory).unwrap();
    let mut core = crate::core::Core::open(&directory).unwrap();
    core.clock = Arc::new(crate::ports::testing::FixedClock(now));
    core.usage = Service::restore(Vec::new(), host, true);
    (core, directory)
}

fn run_background(core: &mut crate::core::Core) {
    let batch = core.usage_automatic_prepare().unwrap().read();
    core.usage_automatic_commit(batch).unwrap();
}

#[test]
fn a_sign_out_keeps_the_last_reading_and_an_expired_plan_clears_it_at_once() {
    use crate::ports::testing::FixedClock;
    use soyeht_protocol::UsageUnavailableReason;
    use soyeht_usage::host::{HttpResult, LocalUsageRead};

    let unauthorized = || HttpResult::Response {
        status: 401,
        retry_after_sec: None,
        body: Vec::new(),
    };
    let host = Arc::new(ScriptedHost::new(vec![
        usage_answer(40),
        unauthorized(),
        unauthorized(),
    ]));
    host.record_opencode(LocalUsageRead::NoDatabase);
    let (mut core, directory) = open_core(host.clone(), 100_000_000);
    let _client = crate::test_panes::human_client(&mut core);

    // First refresh gets a good Codex reading and stores it.
    run_background(&mut core);
    assert_eq!(
        core.usage_list().unwrap()["providers"][1]["primary"]["used"],
        0.4
    );

    // First 401 keeps the current reading (and disk) unchanged.
    core.clock = Arc::new(FixedClock(100_300_000));
    run_background(&mut core);
    let codex = &core.usage_list().unwrap()["providers"][1];
    assert_eq!(codex["state"], "ok");
    assert_eq!(codex["primary"]["used"], 0.4);
    assert_eq!(
        core.store
            .usage_reading(&UsageProvider::Codex)
            .unwrap()
            .unwrap()
            .reading
            .primary
            .unwrap()
            .used,
        0.4
    );

    // The second 401 in a row (after the 10-minute signed-out hold, still inside the 15-minute
    // freshness window) shows it as last known, with the last thing tried as the reason: the
    // program that would renew the sign-in is not installed. A restart shows it until the next
    // read.
    core.clock = Arc::new(FixedClock(100_900_000));
    run_background(&mut core);
    let codex = &core.usage_list().unwrap()["providers"][1];
    assert_eq!(codex["state"], "stale");
    assert_eq!(codex["unavailableReason"], "tool_not_found");
    assert_eq!(codex["primary"]["used"], 0.4);

    drop(core);
    let restored = crate::core::Core::open(&directory).unwrap();
    let codex = &restored.usage_list().unwrap()["providers"][1];
    assert_eq!(codex["state"], "stale");
    assert_eq!(codex["primary"]["used"], 0.4);
    drop(restored);
    std::fs::remove_dir_all(directory).unwrap();

    // Plan expired still clears the last reading immediately on the first failure.
    let current = soyeht_usage::Reading {
        provider: UsageProvider::Opencode,
        state: UsageState::Ok,
        unavailable_reason: None,
        primary: Some(soyeht_usage::Window {
            used: 0.3,
            resets_at: String::new(),
            label: "Weekly".into(),
        }),
        secondary: None,
        activity: None,
        source: soyeht_protocol::UsageSource::OpencodeZaiPlan,
        fetched_at: "t".into(),
        observed_at_sec: 1_000,
    };
    let expired = soyeht_usage::Reading {
        state: UsageState::Unavailable,
        unavailable_reason: Some(UsageUnavailableReason::PlanExpired),
        primary: None,
        fetched_at: "t2".into(),
        observed_at_sec: 1_100,
        ..current.clone()
    };
    assert_eq!(
        super::service::kept_or_failed(Some(&current), expired.clone(), 1, 1_100),
        expired
    );
}

#[test]
fn a_current_reading_that_passes_the_age_limit_is_published_as_stale_once() {
    use crate::ports::testing::FixedClock;

    let host = Arc::new(ScriptedHost::new(vec![usage_answer(40), usage_answer(50)]));
    let (mut core, directory) = open_core(host, 100_000_000);
    let _client = crate::test_panes::human_client(&mut core);

    run_background(&mut core);
    assert_eq!(core.usage_list().unwrap()["providers"][1]["state"], "ok");

    let from = core.store.replay(0).unwrap().0;
    // At the 15-minute limit it is still current.
    core.clock = Arc::new(FixedClock(100_900_000));
    core.usage_expire_stale().unwrap();
    assert!(core.store.replay(from).unwrap().1.is_empty());

    // Past the 15-minute limit it becomes stale and goes out once as usage.changed.
    core.clock = Arc::new(FixedClock(100_901_000));
    core.usage_expire_stale().unwrap();
    assert_eq!(core.usage_list().unwrap()["providers"][1]["state"], "stale");
    let events = core.store.replay(from).unwrap().1;
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].method, "usage.changed");
    assert_eq!(events[0].params["provider"], "codex");
    assert_eq!(events[0].params["state"], "stale");

    // Calling again emits nothing more.
    let after = core.store.replay(0).unwrap().0;
    core.usage_expire_stale().unwrap();
    assert!(core.store.replay(after).unwrap().1.is_empty());

    // A fresh reading whose clock is set back more than a minute also expires once.
    run_background(&mut core);
    let before_jump = core.store.replay(0).unwrap().0;
    core.clock = Arc::new(FixedClock(100_840_000));
    core.usage_expire_stale().unwrap();
    assert_eq!(core.usage_list().unwrap()["providers"][1]["state"], "stale");
    assert_eq!(core.store.replay(before_jump).unwrap().1.len(), 1);

    drop(core);
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn a_panicking_reader_shows_its_kept_reading_as_stale_after_fifteen_minutes() {
    let host = Arc::new(ScriptedHost::new(vec![usage_answer(25)]));
    let mut service = Service::restore(Vec::new(), host.clone(), true);
    let start = 1_000_000;
    let prepared = service
        .prepare_automatic(start, "t", ReadHints::default())
        .unwrap();
    service.commit(prepared.read());
    assert_eq!(
        service.shown(&UsageProvider::Codex, start).state,
        UsageState::Ok
    );

    host.set_panic_http(true);
    let later = start + 901;
    let prepared = service
        .prepare_automatic(later, "t2", ReadHints::default())
        .unwrap();
    let committed = service.commit(prepared.read());
    let codex = committed
        .iter()
        .find(|item| item.shown.provider == UsageProvider::Codex)
        .unwrap();
    assert_eq!(codex.shown.state, UsageState::Stale);
    assert!(codex.changed);
    assert_eq!(
        service.shown(&UsageProvider::Codex, later).state,
        UsageState::Stale
    );
}

#[tokio::test]
async fn automatic_refresh_waits_for_a_client_wakes_on_first_hello_and_then_runs_as_before() {
    use crate::ports::testing::FixedClock;

    let host = Arc::new(ScriptedHost::new(vec![usage_answer(15), usage_answer(30)]));
    let (mut core, directory) = open_core(host, 100_000_000);
    // Neither zero connections nor a pre-handshake connection counts as a client.
    assert!(core.usage_automatic_prepare().is_none());
    crate::test_panes::connect_as(&mut core, soyeht_protocol::Role::Agent, None);
    assert!(
        core.usage_automatic_prepare().is_none(),
        "an agent is not a person"
    );
    let (outbox, _receiver) = crate::outbox::channel();
    core.connect(true, false, outbox).unwrap();
    assert!(core.usage_automatic_prepare().is_none());

    let shared = Arc::new(std::sync::Mutex::new(core));
    let task = tokio::spawn(super::schedule(Arc::clone(&shared)));
    tokio::time::sleep(Duration::from_millis(50)).await;
    {
        let core = shared.lock().unwrap();
        assert_eq!(
            core.usage_list().unwrap()["providers"][1]["state"],
            "unavailable"
        );
    }

    // The first client that says hello wakes the schedule and gets a read at once.
    let _first = crate::test_panes::handshaken_connection(&mut shared.lock().unwrap());
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    loop {
        let ready = {
            let core = shared.lock().unwrap();
            core.usage_list().unwrap()["providers"][1]["state"] == "ok"
        };
        if ready {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "first client did not trigger a usage read"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    task.abort();
    // ignored: the background schedule task was aborted after completing the wake check.
    let _ = task.await;
    {
        let mut core = shared.lock().unwrap();
        assert_eq!(
            core.usage_list().unwrap()["providers"][1]["primary"]["used"],
            0.15
        );
        // With a client connected, the five-minute schedule runs as before.
        core.clock = Arc::new(FixedClock(100_299_000));
        assert!(core.usage_automatic_prepare().is_none());
        core.clock = Arc::new(FixedClock(100_300_000));
        run_background(&mut core);
        assert_eq!(
            core.usage_list().unwrap()["providers"][1]["primary"]["used"],
            0.3
        );
    }
    drop(shared);
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn a_restored_opencode_reading_from_another_provider_is_not_kept_on_failure() {
    let restored = soyeht_usage::Reading {
        provider: UsageProvider::Opencode,
        state: UsageState::Ok,
        unavailable_reason: None,
        primary: Some(soyeht_usage::Window {
            used: 0.42,
            resets_at: String::new(),
            label: "5h".into(),
        }),
        secondary: None,
        activity: None,
        source: soyeht_protocol::UsageSource::OpencodeGoAllowance,
        fetched_at: "t".into(),
        observed_at_sec: 1_000,
    };

    // Switching to another provider after restart must not keep the restored Go reading on error.
    let first_host = host();
    first_host.record_opencode(LocalUsageRead::NoHistory);
    let mut service = Service::restore(vec![restored.clone()], first_host, true);
    pass(&mut service, 1_100, pane_uses("zai-coding-plan/glm-5")).unwrap();
    let shown = service.shown(&UsageProvider::Opencode, 1_100);
    assert_eq!(shown.state, UsageState::LoginNeeded);
    assert_eq!(shown.primary, None);

    // Without a conflicting provider hint, a failure still keeps the restored stale reading.
    let second_host = host();
    second_host.record_opencode(LocalUsageRead::NoHistory);
    let mut service = Service::restore(vec![restored], second_host, true);
    pass(&mut service, 1_100, ReadHints::default()).unwrap();
    let kept = service.shown(&UsageProvider::Opencode, 1_100);
    assert_eq!(kept.state, UsageState::Stale);
    assert_eq!(kept.primary.unwrap().used, 0.42);
}

#[test]
fn a_cleared_opencode_reading_stays_cleared_across_a_restart() {
    let host = host();
    let (mut core, directory) = open_core(host.clone(), 100_000_000);
    let _client = crate::test_panes::human_client(&mut core);

    let first = core
        .usage
        .prepare_automatic(100_000, "t", pane_uses("openai/gpt-5"))
        .unwrap()
        .read();
    core.usage_automatic_commit(first).unwrap();
    assert_eq!(core.usage_list().unwrap()["providers"][3]["state"], "ok");

    // Switching to another provider whose read fails clears the reading in memory and on disk.
    host.record_opencode(LocalUsageRead::NoHistory);
    let second = core
        .usage
        .prepare_automatic(100_100, "t2", pane_uses("zai-coding-plan/glm-5"))
        .unwrap()
        .read();
    core.usage_automatic_commit(second).unwrap();
    assert_eq!(
        core.usage_list().unwrap()["providers"][3]["state"],
        "login_needed"
    );

    drop(core);
    let restored = crate::core::Core::open(&directory).unwrap();
    let opencode = &restored.usage_list().unwrap()["providers"][3];
    assert_eq!(opencode["state"], "login_needed");
    assert!(opencode.get("activity").is_none());
    drop(restored);
    std::fs::remove_dir_all(directory).unwrap();
}
