//! The mode that keeps the computer awake only while an agent works (contract 27, section 7), on a
//! running engine with the test agent: the lock is taken for its turn and let go after the grace.
//! The test engine holds a stand-in lock, so nothing keeps this computer awake.

use super::*;

/// Long enough to see the lock still held after the turn on a busy machine.
const GRACE: Duration = Duration::from_secs(3);

/// The state, why it is paused, and whether a time of release is told.
fn state(client: &mut Client) -> (Value, Value, bool) {
    let status = client.call("power.status", json!({}));
    let release = status["releaseAt"].is_string();
    (
        status["state"].clone(),
        status["pausedReason"].clone(),
        release,
    )
}

fn set(client: &mut Client, key: &str, value: bool) {
    client.call(
        "settings.set",
        json!({"key":key,"value":value,"idempotencyKey":Uuid::new_v4().to_string()}),
    );
}

#[test]
fn the_computer_is_kept_awake_while_the_agent_works_and_for_the_grace_after() {
    let grace = GRACE.as_millis().to_string();
    let rig = Rig::with_environment(&[("SOYEHT_TEST_KEEP_AWAKE_GRACE_MS", &grace)]);
    let (mut client, pane) = rig.agent();
    set(&mut client, "power.keepAwakeOnlyWhileAgentsWork", true);
    set(&mut client, "power.keepAwake", true);
    let idle = (json!("paused"), json!("no_agent_working"), false);
    assert_eq!(state(&mut client), idle);

    // A turn that the test ends itself. A cancel would not do: the lock is taken for a prompt that
    // still waits in the queue too, where there is no turn to cancel yet, and an agent that answers
    // a cancel too late is stopped.
    let session = start_held_turn(&mut client, &pane);
    wait_until("the lock was not taken for the turn", || {
        state(&mut client) == (json!("held"), Value::Null, false)
    });

    wait_until("the agent did not begin the turn", || {
        rig.held_turn(&session, "started").exists()
    });

    let stopped = Instant::now();
    fs::write(rig.held_turn(&session, "release"), b"go on").unwrap();
    client.wait_state(&pane, "idle");
    wait_until("the grace was not told", || {
        state(&mut client) == (json!("held"), Value::Null, true)
    });
    wait_until("the lock was not let go after the grace", || {
        state(&mut client) == idle
    });
    assert!(stopped.elapsed() >= GRACE, "let go before the grace ended");
}
