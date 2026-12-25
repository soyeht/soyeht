//! What an agent printed is shown before it is on the disk (ADR 0095). The supervisor keeps it until
//! it is there to stay, so an engine that is killed before that loses nothing and shows nothing twice.

use super::disk_work_off_the_lock::Gate;
use super::native_permissions_and_modes::run_turn;
use super::permissions_and_queue::held_process;
use super::*;
use soyeht_platform::testing::Held;

/// What the test agent prints in every turn.
const PRINTED: &str = "Checking the test request.";

/// What the supervisor still holds of the output of the process `pid`, with no engine running.
fn retained(rig: &Rig, pid: &Value) -> String {
    let (mut supervisor, instance_id) = held_process(rig, pid);
    let (mut bytes, mut from_seq) = (Vec::new(), 0);
    loop {
        let drain = Request::Drain {
            instance_id: instance_id.clone(),
            from_seq,
        };
        let Response::Output(output) = supervisor.request(drain).unwrap() else {
            panic!("retained output");
        };
        bytes.extend(STANDARD.decode(output.bytes).unwrap());
        from_seq = output.next_seq;
        if from_seq == output.end_seq {
            return String::from_utf8(bytes).unwrap();
        }
    }
}

/// Kills the engine, which showed the turn of the pane and has it not on the disk, lets the disk go on
/// with `release`, and checks that the next engine has the conversation once.
fn assert_nothing_is_lost(mut rig: Rig, mut client: Client, pane: &str, release: impl FnOnce()) {
    let said = |client: &mut Client| -> Vec<(Value, Value)> {
        let items = transcript_items(client, pane).into_iter();
        items
            .map(|item| (item["role"].clone(), item["text"].clone()))
            .collect()
    };
    let before = said(&mut client);
    let pid = client.pane(pane)["pid"].clone();
    drop(client);
    rig.kill_engine();
    assert!(
        retained(&rig, &pid).contains(PRINTED),
        "the supervisor was told to drop what is not on the disk"
    );
    release();
    rig.start();

    let mut client = rig.client();
    run_turn(&mut client, pane, "again");
    assert_eq!(client.pane(pane)["pid"], pid, "the agent was started again");
    let after = said(&mut client);
    assert_eq!(after[..before.len()], before);
    let again = after[before.len()..].iter();
    assert_eq!(
        again.filter(|(_, text)| text == PRINTED).count(),
        1,
        "{after:?}"
    );
}

#[test]
fn an_engine_killed_before_it_wrote_what_an_agent_printed_reads_it_again() {
    let rig = Rig::new();
    let (mut client, pane) = rig.agent();
    let gate = Gate::close(&rig, &format!("pane.write:{pane}"));
    run_turn(&mut client, &pane, "first");
    gate.wait_for(1);
    let open = gate.outlive_the_engine();
    assert_nothing_is_lost(rig, client, &pane, open);
}

/// The output of the new agent starts where that of the old one ended, which the log has not.
#[test]
fn an_engine_killed_after_a_switch_reads_the_new_agent_from_its_start() {
    let rig = Rig::new();
    let (mut client, pane) = rig.agent();
    rig.install_switch_harnesses();
    let gate = Gate::close(&rig, &format!("pane.write:{pane}"));
    run_turn(&mut client, &pane, "first");
    client.call(
        "pane.harness.switch",
        json!({"paneId":pane,"harness":"next-agent","idempotencyKey":"switch"}),
    );
    run_turn(&mut client, &pane, "second");
    let open = gate.outlive_the_engine();
    assert_nothing_is_lost(rig, client, &pane, open);
}

#[test]
fn the_supervisor_keeps_what_an_agent_printed_until_its_flush_ends() {
    let rig = Rig::with_environment(&[("SOYEHT_TEST_HELD_DISK", "1")]);
    let (mut client, pane) = rig.agent();
    let disk = Held::at(rig.path.join("test-hold-disk")).unwrap();
    run_turn(&mut client, &pane, "first");
    wait_until("a flush of the output", || disk.reached("flush"));
    assert_nothing_is_lost(rig, client, &pane, || drop(disk));
}
