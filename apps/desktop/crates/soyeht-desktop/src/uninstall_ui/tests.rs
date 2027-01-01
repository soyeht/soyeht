use super::*;
use crate::workbench::machines::testing;
use gpui::{Entity, TestAppContext};
use serde_json::json;
use soyeht_client::{
    Event, Snapshot,
    quit_rule::Quit,
    uninstall::{Projects, Uninstall, Way},
};
use soyeht_protocol::client_policy::MACHINE_PROBE_MS;
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

fn prepared(cx: &mut TestAppContext) -> Entity<Workbench> {
    let wb = testing::window(cx, false);
    wb.update(cx, |this, cx| {
        let f = json!({
            "fileId": "m", "paneId": "t", "workspaceId": "w", "path": "a.rs", "language": "rust",
            "revision": "1", "diskRevision": "1", "lineCount": 1, "byteCount": "3", "dirty": true,
            "conflicted": false, "watching": true
        });
        testing::tell(
            this,
            vec![
                Event::Connected(Snapshot {
                    files: vec![testing::typed(f.clone())],
                    ..testing::snapshot("editor")
                }),
                testing::page_of_ab(f),
            ],
            cx,
        );
        this.state.editors.insert("t", "x");
        this.uninstall = Uninstall::of(Way::Ask { afterwards: None });
        this.uninstall.ask();
        this.uninstall.found(Some(Projects {
            path: "/p".into(),
            folders: 1,
        }));
        this.uninstall.toggle_projects();
    });
    wb
}

#[gpui::test]
fn uninstall_wait_locks_cancels_and_reads_projects_at_start(cx: &mut TestAppContext) {
    let ran = Arc::new(Mutex::new(Vec::new()));
    let cmd = || {
        let log = ran.clone();
        move |d, p| {
            log.lock().unwrap().push((d, p));
            Ok(())
        }
    };
    let wb = prepared(cx);
    wb.update(cx, |this, cx| {
        answer_with(this, true, cmd(), cx);
        assert!(this.uninstall.waiting() && this.uninstall.busy());
        act(this, UninstallAct::ToggleProjects, cx);
        act(this, UninstallAct::Cancel, cx);
        assert!(
            this.uninstall.deletes_projects()
                && !this.uninstall.shown()
                && this.quit.rule == Quit::Open
        );
    });
    cx.executor()
        .advance_clock(Duration::from_millis(MACHINE_PROBE_MS + 100));
    cx.run_until_parked();
    wb.read_with(cx, |this, _| assert_eq!(this.quit.rule, Quit::Open));
    assert!(ran.lock().unwrap().is_empty());
    let wb = prepared(cx);
    let mut step = |act: &dyn Fn(&mut Workbench, &mut Context<Workbench>)| {
        wb.update(cx, |this, cx| act(this, cx));
        cx.run_until_parked();
    };
    step(&|this, cx| {
        testing::tell(this, vec![Event::Disconnected("off".into())], cx);
        answer_with(this, true, cmd(), cx);
    });
    step(&|this, cx| quit::answer(this, false, cx));
    step(&|this, cx| {
        assert!(!this.uninstall.busy());
        act(this, UninstallAct::ToggleProjects, cx);
        answer_with(this, true, cmd(), cx);
    });
    step(&|this, cx| quit::answer(this, true, cx));
    assert_eq!(*ran.lock().unwrap(), [(true, false)]);
}

#[gpui::test]
fn reopened_uninstall_sheet_ignores_stale_wait_callback(cx: &mut TestAppContext) {
    let ran = Arc::new(Mutex::new(Vec::new()));
    let log = ran.clone();
    let wb = prepared(cx);
    wb.update(cx, |this, cx| {
        testing::tell(this, vec![Event::Disconnected("off".into())], cx);
        answer_with(
            this,
            true,
            move |d, p| {
                log.lock().unwrap().push((d, p));
                Ok(())
            },
            cx,
        );
        this.uninstall.cancel();
        this.uninstall.ask();
    });
    cx.run_until_parked();
    wb.update(cx, |this, cx| quit::answer(this, true, cx));
    cx.run_until_parked();
    wb.read_with(cx, |this, _| {
        assert!(!this.uninstall.working() && this.quit.rule == Quit::Open);
    });
    assert!(ran.lock().unwrap().is_empty());
}
