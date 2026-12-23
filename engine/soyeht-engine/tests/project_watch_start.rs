//! Starting the project tree watcher must not stall the engine (ADR 0079). The system's
//! file-event service can take a second or more to start a stream on a busy machine, and
//! `project.tree.watch` used to start it with the Core lock held, so every request and the
//! terminal output of every pane waited too (`engine.core_lock_slow purpose=dispatch`).
//! Here the service of the test engine does not answer until the test lets it
//! (`test-hold-watch-start`): what the engine still does meanwhile, it does without waiting for it.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use serde_json::json;
use soyeht_platform::testing::Held;
use std::{
    fs, thread,
    time::{Duration, Instant},
};
use support::{Rig, Ticker, wait_until};

#[test]
fn starting_a_project_watcher_does_not_stall_terminal_output_or_requests() {
    let rig = Rig::new();
    let folder = rig.path.join("tree");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("first.txt"), "one\n").unwrap();
    let mut client = rig.client();
    let workspace = client.add_workspace(&folder, "tree");
    let (_, pane) = client.create(&rig);
    let ticker = Ticker::start(&rig, &mut client, &pane);
    let mut watcher = rig.client();
    // Connected before the watch starts: a new connection's greeting waits for the lock too.
    let mut prober = rig.client();

    let service = Held::at(rig.path.join("test-hold-watch-start")).unwrap();
    let watching = watcher.send(
        "project.tree.watch",
        json!({"workspaceId":workspace,"paths":[""]}),
    );
    // Any stream says "start"; this is the project's, because the rig's engine polls the skill
    // folders (`SOYEHT_TEST_SKILL_POLL`) and so starts no other.
    wait_until("the start of the stream", || service.reached("start"));
    ticker.assert_flowing(&mut prober);
    drop(service);
    ticker.finish();
    let reply = watcher.wait(watching);
    assert!(reply.get("error").is_none(), "{reply}");

    // The watch is live: a file created after the reply is announced. The system can deliver
    // file events late, in batches, and sometimes only after a later write, so a new file is
    // created every few seconds until the report arrives, with a deadline far past any load.
    let deadline = Instant::now() + Duration::from_secs(300);
    let mut created = 0;
    let mut next_file = Instant::now();
    loop {
        if Instant::now() >= next_file {
            fs::write(folder.join(format!("later{created}.txt")), "two\n").unwrap();
            created += 1;
            next_file += Duration::from_secs(3);
        }
        // Any request reads the frames that have arrived.
        watcher.call("engine.status", json!({}));
        let told = watcher
            .notifications("project.tree_changed")
            .iter()
            .any(|params| params["workspaceId"] == json!(workspace));
        if told {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "project.tree_changed was not published"
        );
        thread::sleep(Duration::from_millis(50));
    }
}
