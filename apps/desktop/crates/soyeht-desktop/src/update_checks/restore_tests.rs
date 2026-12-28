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
    let calls = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&calls);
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
    let workbench = testing::agent_window(cx);
    workbench.update(cx, |this, cx| {
        this.preferences = None;
        this.updates = Updates::new(true, 0);
        this.updates.finish(Ok(Checked {
            sequence: 1,
            outcome: Outcome::Available(offer),
        }));
        this.spawn_update_loop(cx, move |_| {
            if count.fetch_add(1, Ordering::Relaxed) == 0 {
                Err(Failure::Unreachable)
            } else {
                Ok(Checked {
                    sequence: 2,
                    outcome: Outcome::UpToDate,
                })
            }
        });
    });
    cx.background_executor.run_until_parked();
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    cx.background_executor
        .advance_clock(Duration::from_secs(CHECK_RETRY_SECONDS));
    cx.background_executor.run_until_parked();
    assert_eq!(calls.load(Ordering::Relaxed), 2);
    cx.background_executor
        .advance_clock(Duration::from_secs(CHECK_RETRY_SECONDS));
    cx.background_executor.run_until_parked();
    assert_eq!(calls.load(Ordering::Relaxed), 2);
    cx.background_executor.advance_clock(Duration::from_secs(
        CHECK_INTERVAL_SECONDS - CHECK_RETRY_SECONDS,
    ));
    cx.background_executor.run_until_parked();
    assert_eq!(calls.load(Ordering::Relaxed), 3);
}
