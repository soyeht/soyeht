use crate::workbench::machines::testing;
use gpui::TestAppContext;
use soyeht_client::update::Updates;
use soyeht_protocol::{
    update::{Checked, Offer, Outcome, Package},
    update_policy::{CHECK_INTERVAL_SECONDS, CHECK_RETRY_SECONDS, Failure},
};
use std::{
    fs,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

/// Checks that count in `calls` and find nothing new, but for the one numbered `failed`.
fn failing(
    failed: usize,
    calls: &Arc<AtomicUsize>,
) -> impl Fn(u64) -> Result<Checked, Failure> + Send + Sync + 'static {
    let calls = Arc::clone(calls);
    move |_| match calls.fetch_add(1, Ordering::Relaxed) {
        made if made == failed => Err(Failure::Unreachable),
        made => Ok(Checked {
            sequence: made as u64 + 1,
            outcome: Outcome::UpToDate,
        }),
    }
}

/// How many checks were made once `seconds` more went by.
fn made_after(cx: &TestAppContext, seconds: u64, calls: &AtomicUsize) -> usize {
    cx.background_executor
        .advance_clock(Duration::from_secs(seconds));
    cx.background_executor.run_until_parked();
    calls.load(Ordering::Relaxed)
}

#[gpui::test]
fn unreadable_preferences_leave_automatic_update_checks_off(cx: &mut TestAppContext) {
    let dir = std::env::temp_dir().join(format!("soyeht-upd-bad-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("client-preferences.json"), "{not json").unwrap();
    let workbench = testing::agent_window(cx);
    workbench.update(cx, |this, cx| {
        this.preferences = Some(dir.clone());
        this.start_update_checks(cx);
        assert!(!this.updates.enabled());
    });
    fs::remove_dir_all(dir).unwrap();
}

#[gpui::test]
fn a_failed_check_retries_after_an_hour_and_a_succeeded_one_waits_a_day(cx: &mut TestAppContext) {
    // Held to the end: the checks stop with the window.
    let workbench = testing::agent_window(cx);
    let calls = Arc::new(AtomicUsize::new(0));
    let offer = Offer {
        version: "0.2.0".into(),
        required: false,
        notes_url: "https://github.com/soyeht/soyeht/releases/tag/v0.2.0".into(),
        package: Package {
            url: "https://github.com/soyeht/soyeht/releases/download/v0.2.0/x.zip".into(),
            sha256: "0".repeat(64),
            size: 1,
        },
    };
    workbench.update(cx, |this, cx| {
        this.preferences = None;
        this.updates = Updates::new(true, 0);
        this.updates.finish(Ok(Checked {
            sequence: 1,
            outcome: Outcome::Available(offer),
        }));
        this.spawn_update_loop(cx, failing(0, &calls));
    });
    assert_eq!(made_after(cx, 0, &calls), 1);
    let rest = CHECK_INTERVAL_SECONDS - CHECK_RETRY_SECONDS;
    for (seconds, made) in [
        (CHECK_RETRY_SECONDS, 2),
        (CHECK_RETRY_SECONDS, 2),
        (rest, 3),
    ] {
        assert_eq!(made_after(cx, seconds, &calls), made);
    }
}

#[gpui::test]
fn a_failed_manual_check_is_made_again_after_an_hour_too(cx: &mut TestAppContext) {
    let workbench = testing::agent_window(cx);
    let calls = Arc::new(AtomicUsize::new(0));
    let ask = |cx: &mut TestAppContext, enabled: bool| {
        workbench.update(cx, |this, cx| {
            this.preferences = None;
            this.updates = Updates::new(enabled, 0);
            this.spawn_update_loop(cx, failing(1, &calls));
        });
        made_after(cx, 0, &calls)
    };
    assert_eq!(ask(cx, true), 1);
    assert_eq!(ask(cx, true), 2);
    assert_eq!(made_after(cx, CHECK_RETRY_SECONDS, &calls), 3);
    assert_eq!(ask(cx, false), 3);
}
