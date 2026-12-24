//! What a test waits for or reads of an agent pane.

use super::*;

pub fn transcript_items(client: &mut Client, pane: &str) -> Vec<Value> {
    client.call("pane.transcript", json!({"paneId":pane}))["items"]
        .as_array()
        .unwrap()
        .clone()
}

pub fn create_agent_pane(client: &mut Client, workspace: &Value, harness: &str) -> String {
    client.call(
        "pane.create",
        json!({"workspaceId":workspace,"mode":"agent",
        "harness":harness,"idempotencyKey":Uuid::new_v4().to_string()}),
    )["paneId"]
        .as_str()
        .unwrap()
        .to_owned()
}

pub fn wait_until(what: &str, mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + assertion_timeout();
    while !ready() {
        assert!(Instant::now() < deadline, "timed out waiting for: {what}");
        thread::sleep(Duration::from_millis(20));
    }
}

/// A turn of the test agent that ends only when the test lets it go on (`Rig::held_turn`).
pub const HELD_TURN: &str = "quiet-then-resume";

/// Sends the pane a `HELD_TURN` and returns the session it runs in.
pub fn start_held_turn(client: &mut Client, pane: &str) -> String {
    client.call(
        "pane.prompt",
        json!({"paneId":pane,"text":HELD_TURN,"idempotencyKey":Uuid::new_v4().to_string()}),
    );
    client.pane(pane)["agent"]["sessionId"]
        .as_str()
        .unwrap()
        .to_owned()
}

impl Rig {
    /// The file that says that the `HELD_TURN` of `session` has `started`, which the agent writes,
    /// or the one that lets it go on to its end, its `release`, which the test writes.
    pub fn held_turn(&self, session: &str, sign: &str) -> PathBuf {
        self.path
            .join("native")
            .join(format!("{HELD_TURN}-{session}.{sign}"))
    }

    /// Waits until the supervisor answers. The engine takes requests before that, and so does the
    /// supervisor's socket: only an answer says that the supervisor has written its registry
    /// file, which tests read. Generation 0 is before that of every engine, so asking takes the
    /// supervisor over from none; its refusal is an answer too.
    pub(super) fn wait_for_ptyd(&self) {
        let socket = self.path.join("ptyd.sock");
        wait_until("the supervisor to answer", || {
            matches!(
                PtyClient::connect(&socket, 0),
                Ok(_) | Err(soyeht_ptyd::Error::Remote { .. })
            )
        });
    }
}

pub fn wait_for_user_message(client: &mut Client, pane: &str, text: &str) -> Vec<Value> {
    let deadline = Instant::now() + assertion_timeout();
    loop {
        let items = transcript_items(client, pane);
        if items
            .iter()
            .any(|message| message["role"] == "user" && message["text"] == text)
        {
            return items;
        }
        assert!(Instant::now() < deadline, "{text} was not recorded");
        thread::sleep(Duration::from_millis(20));
    }
}

/// The state of the wake lock, why it is paused, and whether a time of release is told.
pub fn wake_lock(client: &mut Client) -> (Value, Value, bool) {
    let status = client.call("power.status", json!({}));
    let release = status["releaseAt"].is_string();
    (
        status["state"].clone(),
        status["pausedReason"].clone(),
        release,
    )
}

/// The lines of a shell script that wait at `marker` as `testing::wait_while_held` does, and say
/// `what` got there (`testing::Held::reached`).
pub fn waits_while_held(marker: &Path, what: &str) -> String {
    format!(
        "if [ -e '{0}' ]; then cp '{0}' '{0}.{what}'; while [ -e '{0}' ]; do sleep 0.02; done; fi",
        marker.display()
    )
}
