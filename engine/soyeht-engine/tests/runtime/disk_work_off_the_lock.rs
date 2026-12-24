//! A request that reads the disk does it off the Core lock (ADR 0079): while its disk work is held
//! back, another connection's request is answered and a terminal still prints. The test opens and
//! closes the gate (`Hooks::before_disk_work`), so nothing here depends on how long a wait is.

use super::*;

/// What the engine reads before each piece of disk work, and what it writes while it waits there.
const GATE: &str = "test-hold-disk-work";
const HELD: &str = "test-disk-work-held";
/// The line it writes there for a request that does its disk work while it holds the lock.
const UNDER_THE_LOCK: &str = "under the lock";
/// The line it writes there when it let a request go by itself.
const GIVEN_UP: &str = "given up";
/// A harness whose terminal program is the stub `codex`.
const HARNESS: &str = "registry.codex-acp";

/// Holds back the disk work of `method`'s requests until it is dropped.
struct Gate<'a>(&'a Rig);

impl<'a> Gate<'a> {
    fn close(rig: &'a Rig, method: &str) -> Self {
        fs::write(rig.path.join(GATE), method).unwrap();
        Self(rig)
    }

    /// How many requests wait at the gate. A request that holds the lock there is what these tests
    /// are against. The engine also lets a request go after a while, whatever the test does: a host
    /// too slow for that says nothing about the lock, and fails under its own name.
    fn holding(&self) -> usize {
        let held = fs::read_to_string(self.0.path.join(HELD)).unwrap_or_default();
        let says = |note: &str| held.lines().any(|line| line == note);
        assert!(
            !says(UNDER_THE_LOCK),
            "the request does its disk work under the Core lock"
        );
        assert!(
            !says(GIVEN_UP),
            "the hold limit passed on a slow host before the test was done with the gate"
        );
        held.lines().count()
    }

    fn wait_for(&self, requests: usize) {
        wait_until("the disk work of the request", || {
            self.holding() == requests
        });
    }
}

impl Drop for Gate<'_> {
    fn drop(&mut self) {
        fs::remove_file(self.0.path.join(GATE)).unwrap();
    }
}

/// Asks `client`'s shell pane to print something new and reads until `watcher` gets it.
fn assert_prints(client: &mut Client, pane: &str, watcher: &mut Client) {
    // The sum is in what the shell prints and not in the echo of what is typed.
    client.call(
        "pane.input",
        json!({"paneId":pane,"bytes":STANDARD.encode("echo printed-$((40+2))\n"),
            "idempotencyKey":Uuid::new_v4().to_string()}),
    );
    let deadline = Instant::now() + assertion_timeout();
    let mut shown = Vec::new();
    while !String::from_utf8_lossy(&shown).contains("printed-42") {
        assert!(Instant::now() < deadline, "the shell never printed");
        let frame = Frame::read_from(&mut watcher.socket).unwrap();
        if let Frame::Terminal { bytes, .. } = frame.expect("the engine closed the watcher") {
            shown.extend(bytes);
        }
    }
}

/// Sends a request that reads the disk, holds it there, and checks that the others are served
/// meanwhile. Returns the reply it gets once the gate opens.
fn reply_after_the_others(rig: &Rig, asker: &mut Client, method: &str, params: Value) -> Value {
    let mut other = rig.client();
    let (_, shell) = other.create(rig);
    let mut watcher = rig.client();
    watcher.tail(&shell);

    let gate = Gate::close(rig, method);
    let request = asker.send(method, params);
    gate.wait_for(1);
    other.call("engine.status", json!({}));
    assert_prints(&mut other, &shell, &mut watcher);
    assert_eq!(gate.holding(), 1, "{method} left the gate by itself");
    drop(gate);
    asker.wait(request)
}

/// The write of a terminal's output to its history waits for the disk (ADR 0095): meanwhile the
/// others are served, the terminal itself goes on, and who opens it reads what is not written yet.
#[test]
fn a_terminal_whose_history_waits_for_the_disk_holds_back_nobody() {
    let rig = Rig::new();
    let (mut asker, mut other) = (rig.client(), rig.client());
    let folder = rig.path.join("slow");
    fs::create_dir(&folder).unwrap();
    let (_, slow) = asker.create_in(&folder, "slow-pane");
    let (_, shell) = other.create(&rig);
    let (mut slow_watcher, mut watcher) = (rig.client(), rig.client());
    slow_watcher.tail(&slow);
    watcher.tail(&shell);

    let gate = Gate::close(&rig, &format!("pane.write:{slow}"));
    assert_prints(&mut asker, &slow, &mut slow_watcher);
    gate.wait_for(1);
    other.call("engine.status", json!({}));
    assert_prints(&mut other, &shell, &mut watcher);
    assert_prints(&mut asker, &slow, &mut slow_watcher);
    let (_, replay) = rig.client().tail(&slow);
    let shown = replay.iter().flat_map(|frame| match frame {
        Frame::Terminal { bytes, .. } => bytes.as_slice(),
        _ => &[],
    });
    let shown = shown.copied().collect::<Vec<_>>();
    let printed = String::from_utf8_lossy(&shown)
        .matches("printed-42")
        .count();
    assert_eq!(printed, 2, "the replay lacks what is not written yet");
    assert_eq!(gate.holding(), 1, "the write left the gate by itself");
}

fn harness_terminal(workspace: &str, key: &str) -> Value {
    json!({"workspaceId":workspace,"mode":"terminal","harness":HARNESS,"idempotencyKey":key})
}

/// The panes of the snapshot that run in `workspace`.
fn panes_of(client: &mut Client, workspace: &str) -> Vec<Value> {
    let mut panes = client.section("panes");
    panes.retain(|pane| pane["workspaceId"] == workspace);
    panes
}

#[test]
fn listing_a_project_folder_holds_back_nobody_else() {
    let rig = Rig::new();
    let folder = rig.path.join("listed");
    fs::create_dir_all(folder.join("src")).unwrap();
    fs::write(folder.join("note.txt"), "one\n").unwrap();
    let mut asker = rig.client();
    let workspace = asker.add_workspace(&folder, "listed");

    let reply = reply_after_the_others(
        &rig,
        &mut asker,
        "project.tree.list",
        json!({"workspaceId":workspace,"path":""}),
    );

    assert_eq!(reply["result"]["entries"][0]["name"], "src", "{reply}");
    assert_eq!(reply["result"]["entries"][1]["name"], "note.txt");
}

#[test]
fn starting_a_harness_in_a_terminal_holds_back_nobody_else() {
    let rig = Rig::new();
    rig.install_stub_executable("codex");
    let mut asker = rig.subscribed_client();
    let workspace = asker.add_workspace(&rig.path, "harness");

    let reply = reply_after_the_others(
        &rig,
        &mut asker,
        "pane.create",
        harness_terminal(&workspace, "harness-pane"),
    );

    let pane = reply["result"]["paneId"].as_str().expect("a pane");
    // The client heard of the pane, under its harness's name, before it got the answer.
    let created = asker.notifications("pane.created");
    let created = created
        .iter()
        .find(|created| created["pane"]["paneId"] == pane)
        .expect("the pane was announced before the reply");
    let name = created["pane"]["name"].as_str().unwrap();
    assert!(name.ends_with(" Terminal") && name != " Terminal", "{name}");
}

#[test]
fn a_harness_terminal_that_cannot_start_is_refused_as_before() {
    let rig = Rig::new();
    let mut client = rig.client();
    let workspace = client.add_workspace(&rig.path, "refused");
    let mut refused = |change: Value| {
        let mut params = harness_terminal(&workspace, &Uuid::new_v4().to_string());
        params
            .as_object_mut()
            .unwrap()
            .extend(change.as_object().unwrap().clone());
        let reply = client.request("pane.create", params);
        reply["error"]["data"]["kind"].as_str().unwrap().to_owned()
    };

    assert_eq!(
        refused(json!({"harness":"registry.unknown"})),
        "harness_unavailable"
    );
    // The folder is looked at before the harness, and the workspace before both.
    let missing = json!({"harness":"registry.unknown","cwd":rig.path.join("missing")});
    assert_eq!(refused(missing.clone()), "invalid_params");
    let mut nowhere = missing;
    nowhere["workspaceId"] = json!(Uuid::new_v4().to_string());
    assert_eq!(refused(nowhere), "not_found");
    assert!(panes_of(&mut client, &workspace).is_empty());
}

/// The same request sent twice finds no stored answer either time while the disk work of the first
/// is held; the second is answered with the pane of the first, and starts nothing.
#[test]
fn a_repeated_harness_terminal_request_makes_one_pane() {
    let rig = Rig::new();
    rig.install_stub_executable("codex");
    let (mut first, mut second) = (rig.client(), rig.client());
    let workspace = first.add_workspace(&rig.path, "repeated");

    let gate = Gate::close(&rig, "pane.create");
    let requests = [&mut first, &mut second]
        .map(|client| client.send("pane.create", harness_terminal(&workspace, "same-key")));
    gate.wait_for(2);
    drop(gate);

    let replies = [first.wait(requests[0]), second.wait(requests[1])];
    assert!(replies[0]["result"]["paneId"].is_string(), "{replies:?}");
    assert_eq!(replies[0]["result"], replies[1]["result"]);
    assert_eq!(panes_of(&mut first, &workspace).len(), 1);
    let sessions = fs::read_dir(rig.path.join("sessions")).unwrap().count();
    assert_eq!(
        sessions, 1,
        "the repeat left the folder of a pane nobody has"
    );
}

/// A workspace that closes while the disk work runs gets no pane.
#[test]
fn a_workspace_closed_meanwhile_gets_no_harness_terminal() {
    let rig = Rig::new();
    rig.install_stub_executable("codex");
    let (mut asker, mut other) = (rig.client(), rig.client());
    let workspace = asker.add_workspace(&rig.path, "closing");

    let gate = Gate::close(&rig, "pane.create");
    let request = asker.send("pane.create", harness_terminal(&workspace, "late-pane"));
    gate.wait_for(1);
    other.call(
        "workspace.close",
        json!({"workspaceId":workspace,"idempotencyKey":"close"}),
    );
    drop(gate);

    let reply = asker.wait(request);
    assert_eq!(reply["error"]["data"]["kind"], "not_found", "{reply}");
    assert!(panes_of(&mut other, &workspace).is_empty());
}
