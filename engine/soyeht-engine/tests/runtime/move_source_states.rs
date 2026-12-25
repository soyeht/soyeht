//! The source rows of contract 26, section 8.3, that need the test hooks: the lease, a commit
//! cut short by a restart, a cancel while the packing runs, a folder over the limits, and what a
//! move leaves on the disk.

use super::move_check::{agent_over, clone_of_origin};
use super::move_source::{assert_harness_ready, call_error, dirty_clone, prepare, status, updated};
use super::*;

fn moves_directory(rig: &Rig, id: &str) -> PathBuf {
    rig.path.join("moves").join(id)
}

fn commit(client: &mut Client, id: &str, key: &str) -> Value {
    client.call("move.commit", json!({"moveId":id,"idempotencyKey":key}))
}

#[test]
fn a_forced_release_is_refused_while_the_lease_runs_and_accepted_after_it() {
    let rig = Rig::new();
    fs::write(rig.path.join("test-move-lease-sec"), "5").unwrap();
    let work = dirty_clone(&rig, "move-states-lease");
    let mut client = rig.subscribed_client();
    let (_, pane) = agent_over(&rig, &mut client, &work, "lease");
    prepare(&mut client, &pane, "move-lease");
    updated(&mut client, "move-lease", "prepared");
    assert!(moves_directory(&rig, "move-lease").is_dir());
    commit(&mut client, "move-lease", "commit-lease");
    updated(&mut client, "move-lease", "committed");
    // Asked at once, while the lease runs: the lease is longer than the work of this test.
    let early = call_error(
        &mut client,
        "move.cancel",
        json!({"moveId":"move-lease","force":true,"idempotencyKey":"force-early"}),
    );
    assert_eq!(early["data"]["moveReason"], "lease_running");
    // The target has what it needs once the source commits: the parts are no longer kept or served.
    wait_until("the artifacts of a committed move are removed", || {
        !moves_directory(&rig, "move-lease").exists()
    });
    let gone = call_error(
        &mut client,
        "move.part.get",
        json!({"moveId":"move-lease","artifact":"git","index":0}),
    );
    assert_eq!(gone["data"]["kind"], "not_found");

    // The engine counts whole seconds from the commit, so the wait is the lease and more.
    thread::sleep(Duration::from_millis(6200));
    let forced = client.call(
        "move.cancel",
        json!({"moveId":"move-lease","force":true,"idempotencyKey":"force-late"}),
    );
    assert_eq!(forced["state"], "released");
    let released = updated(&mut client, "move-lease", "released");
    assert_eq!(released["reason"], "forced");
    assert_harness_ready(&mut client, "after the release by force");
    client.wait_state(&pane, "idle");
}

#[test]
fn a_commit_cut_short_by_a_restart_is_prepared_again_and_can_be_asked_again() {
    let mut rig = Rig::new();
    fs::write(rig.path.join("test-move-commit-delay-ms"), "60000").unwrap();
    let work = dirty_clone(&rig, "move-states-restart");
    let mut client = rig.subscribed_client();
    let (_, pane) = agent_over(&rig, &mut client, &work, "restart");
    prepare(&mut client, &pane, "move-cut");
    updated(&mut client, "move-cut", "prepared");
    let answer = commit(&mut client, "move-cut", "commit-cut");
    assert_eq!(answer["state"], "committing");
    // A second commit while the read runs is the same answer, and a cancel waits for it.
    assert_eq!(
        commit(&mut client, "move-cut", "commit-again")["state"],
        "committing"
    );
    let busy = call_error(
        &mut client,
        "move.cancel",
        json!({"moveId":"move-cut","idempotencyKey":"cancel-committing"}),
    );
    assert_eq!(busy["data"]["kind"], "pane_busy");

    fs::remove_file(rig.path.join("test-move-commit-delay-ms")).unwrap();
    rig.kill_engine();
    rig.start();
    let mut client = rig.subscribed_client();
    wait_until("a commit that was reading is prepared again", || {
        status(&mut client, "move-cut")["state"] == "prepared"
    });
    assert_eq!(client.pane(&pane)["move"]["state"], "prepared");
    commit(&mut client, "move-cut", "commit-after-restart");
    let committed = updated(&mut client, "move-cut", "committed");
    assert_eq!(committed["commitSeq"], "1");
}

#[test]
fn a_commit_whose_read_does_not_start_is_prepared_again_and_a_repeat_is_a_new_attempt() {
    let rig = Rig::new();
    let fault = rig.path.join("test-fail-move-commit-start");
    let work = dirty_clone(&rig, "move-states-no-read");
    let mut client = rig.subscribed_client();
    let (_, pane) = agent_over(&rig, &mut client, &work, "no-read");
    prepare(&mut client, &pane, "move-no-read");
    updated(&mut client, "move-no-read", "prepared");
    fs::write(&fault, "").unwrap();
    let asked = json!({"moveId":"move-no-read","idempotencyKey":"commit-no-read"});
    // The same request twice: neither is answered `committing`.
    for _ in 0..2 {
        let error = call_error(&mut client, "move.commit", asked.clone());
        assert_eq!(error["data"]["kind"], "internal_error", "{error}");
        let row = status(&mut client, "move-no-read");
        assert_eq!(row["state"], "prepared", "{row}");
        assert_eq!(row["reason"], "commit_failed", "{row}");
        assert_eq!(client.pane(&pane)["move"]["state"], "prepared");
    }
    // Once the read can start, that request starts it.
    fs::remove_file(&fault).unwrap();
    let answer = client.call("move.commit", asked.clone());
    assert_eq!(answer["state"], "committing");
    updated(&mut client, "move-no-read", "committed");
    assert_eq!(client.call("move.commit", asked)["state"], "committing");

    // And a move whose read did not start is released at once, with no restart.
    let other = dirty_clone(&rig, "move-states-no-read-cancel");
    let (_, pane) = agent_over(&rig, &mut client, &other, "no-read-cancel");
    prepare(&mut client, &pane, "move-given-up");
    updated(&mut client, "move-given-up", "prepared");
    fs::write(&fault, "").unwrap();
    call_error(
        &mut client,
        "move.commit",
        json!({"moveId":"move-given-up","idempotencyKey":"commit-given-up"}),
    );
    let cancelled = client.call(
        "move.cancel",
        json!({"moveId":"move-given-up","idempotencyKey":"cancel-given-up"}),
    );
    assert_eq!(cancelled["state"], "released");
    client.wait_state(&pane, "idle");
}

#[test]
fn a_cancel_while_the_packing_runs_releases_the_pane_and_leaves_nothing_on_the_disk() {
    let rig = Rig::new();
    fs::write(rig.path.join("test-move-pack-delay-ms"), "1500").unwrap();
    let work = dirty_clone(&rig, "move-states-pack");
    let mut client = rig.subscribed_client();
    let (_, pane) = agent_over(&rig, &mut client, &work, "pack");
    let started = prepare(&mut client, &pane, "move-pack");
    assert_eq!(started["state"], "preparing");
    assert_eq!(client.pane(&pane)["move"]["state"], "preparing");
    // The fence holds while it packs.
    let busy = call_error(
        &mut client,
        "pane.prompt",
        json!({"paneId":pane,"text":"hi","idempotencyKey":"prompt-packing"}),
    );
    assert_eq!(busy["data"]["kind"], "pane_busy");
    let cancelled = client.call(
        "move.cancel",
        json!({"moveId":"move-pack","idempotencyKey":"cancel-packing"}),
    );
    assert_eq!(cancelled["state"], "released");
    assert_eq!(
        updated(&mut client, "move-pack", "released")["reason"],
        "cancelled"
    );
    client.wait_state(&pane, "idle");
    // The job that was packing finishes after the release, and what it wrote goes too.
    thread::sleep(Duration::from_millis(2500));
    wait_until("the artifacts of a cancelled move are removed", || {
        !moves_directory(&rig, "move-pack").exists()
    });
    assert_eq!(status(&mut client, "move-pack")["state"], "released");
}

#[test]
fn a_folder_over_the_limits_is_released_with_the_reason_and_leaves_nothing() {
    let rig = Rig::new();
    let (_, work) = clone_of_origin(&rig.path.join("move-states-large"));
    // Ten files under the size of one file the move carries, over the size of the bundle together.
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    for index in 0..10 {
        let bytes: Vec<u8> = (0..7 * 1024 * 1024)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                seed.to_le_bytes()[0]
            })
            .collect();
        fs::write(work.join(format!("large-{index}.bin")), bytes).unwrap();
    }
    let mut client = rig.subscribed_client();
    let (_, pane) = agent_over(&rig, &mut client, &work, "large");
    prepare(&mut client, &pane, "move-large");
    let released = updated(&mut client, "move-large", "released");
    assert_eq!(released["reason"], "too_large");
    client.wait_state(&pane, "idle");
    wait_until("the artifacts of a refused move are removed", || {
        !moves_directory(&rig, "move-large").exists()
    });
}
