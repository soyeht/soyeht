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
pub(super) struct Gate<'a>(&'a Rig);

impl<'a> Gate<'a> {
    pub(super) fn close(rig: &'a Rig, method: &str) -> Self {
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

    pub(super) fn wait_for(&self, requests: usize) {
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
pub(super) fn reply_after_the_others(
    rig: &Rig,
    asker: &mut Client,
    method: &str,
    params: Value,
) -> Value {
    let request = others_served_during(rig, method, || asker.send(method, params));
    asker.wait(request)
}

/// Holds the disk work of the request of `method` that `ask` makes, checks that the others are
/// served meanwhile, and lets it go.
pub(super) fn others_served_during<T>(rig: &Rig, method: &str, ask: impl FnOnce() -> T) -> T {
    let mut other = rig.client();
    let (_, shell) = other.create(rig);
    let mut watcher = rig.client();
    watcher.tail(&shell);

    let gate = Gate::close(rig, method);
    let asked = ask();
    gate.wait_for(1);
    other.call("engine.status", json!({}));
    assert_prints(&mut other, &shell, &mut watcher);
    assert_eq!(gate.holding(), 1, "{method} left the gate by itself");
    drop(gate);
    asked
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
pub(super) fn panes_of(client: &mut Client, workspace: &str) -> Vec<Value> {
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
/// is held; the second is answered with the pane of the first, and starts nothing. `params` makes
/// the request from a workspace and a key.
pub(super) fn assert_a_repeat_makes_one_pane(rig: &Rig, params: fn(&str, &str) -> Value) {
    let (mut first, mut second) = (rig.client(), rig.client());
    let workspace = first.add_workspace(&rig.path, "repeated");

    let gate = Gate::close(rig, "pane.create");
    let requests = [&mut first, &mut second]
        .map(|client| client.send("pane.create", params(&workspace, "same-key")));
    gate.wait_for(2);
    drop(gate);

    let replies = [first.wait(requests[0]), second.wait(requests[1])];
    assert!(replies[0]["result"]["paneId"].is_string(), "{replies:?}");
    assert_eq!(replies[0]["result"], replies[1]["result"]);
    assert_eq!(panes_of(&mut first, &workspace).len(), 1);
    assert_eq!(
        session_folders(rig),
        1,
        "the repeat left the folder of a pane nobody has"
    );
}

/// A workspace that closes while the disk work runs gets no pane.
pub(super) fn assert_a_closed_workspace_gets_no_pane(rig: &Rig, params: fn(&str, &str) -> Value) {
    let (mut asker, mut other) = (rig.client(), rig.client());
    let workspace = asker.add_workspace(&rig.path, "closing");

    let gate = Gate::close(rig, "pane.create");
    let request = asker.send("pane.create", params(&workspace, "late-pane"));
    gate.wait_for(1);
    other.call(
        "workspace.close",
        json!({"workspaceId":workspace,"idempotencyKey":"close"}),
    );
    drop(gate);

    let reply = asker.wait(request);
    assert_eq!(reply["error"]["data"]["kind"], "not_found", "{reply}");
    assert!(panes_of(&mut other, &workspace).is_empty());
    assert_eq!(session_folders(rig), 0);
}

/// How many panes ever got the folder of a session.
pub(super) fn session_folders(rig: &Rig) -> usize {
    fs::read_dir(rig.path.join("sessions")).map_or(0, Iterator::count)
}

#[test]
fn a_repeated_harness_terminal_request_makes_one_pane() {
    let rig = Rig::new();
    rig.install_stub_executable("codex");
    assert_a_repeat_makes_one_pane(&rig, harness_terminal);
}

#[test]
fn a_workspace_closed_meanwhile_gets_no_harness_terminal() {
    let rig = Rig::new();
    rig.install_stub_executable("codex");
    assert_a_closed_workspace_gets_no_pane(&rig, harness_terminal);
}

/// A project of one folder, `big`, that holds `inside.txt`, and its workspace.
fn project_with_a_folder(rig: &Rig, client: &mut Client) -> (std::path::PathBuf, String) {
    let project = rig.path.join("project");
    fs::create_dir_all(project.join("big/deep")).unwrap();
    fs::write(project.join("big/inside.txt"), "one\n").unwrap();
    let workspace = client.add_workspace(&project, "project");
    (project, workspace)
}

fn deletion(workspace: &str, path: &str, key: &str) -> Value {
    json!({"workspaceId":workspace,"path":path,"permanent":true,"idempotencyKey":key})
}

/// The kind and the sentence of the error `client` gets.
fn refusal(client: &mut Client, method: &str, params: Value) -> (String, String) {
    let reply = client.request(method, params);
    let error = &reply["error"];
    let said = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    (said(&error["data"]["kind"]), said(&error["message"]))
}

/// Deletes the folder of a new project while the others are served, and returns the project and the
/// reply.
fn delete_beside_the_others(rig: &Rig, permanent: bool) -> (std::path::PathBuf, Value) {
    let mut asker = rig.client();
    let (project, workspace) = project_with_a_folder(rig, &mut asker);
    let mut request = deletion(&workspace, "big", "delete");
    request["permanent"] = json!(permanent);
    let reply = reply_after_the_others(rig, &mut asker, "project.entry.delete", request);
    (project, reply)
}

#[test]
fn deleting_a_folder_holds_back_nobody_else() {
    let rig = Rig::new();
    let (project, reply) = delete_beside_the_others(&rig, true);
    assert_eq!(reply["result"]["outcome"], "deleted", "{reply}");
    assert!(!project.join("big").exists());
}

/// The trash is the same job. This engine has none here, so the person is asked first and nothing is
/// removed; on a Mac the test would put a folder in the person's trash.
#[cfg(not(target_os = "macos"))]
#[test]
fn moving_to_the_trash_holds_back_nobody_else() {
    let rig = Rig::new();
    let (project, reply) = delete_beside_the_others(&rig, false);
    assert_eq!(reply["result"]["outcome"], "needs_confirmation", "{reply}");
    assert!(project.join("big/inside.txt").exists());
}

/// A delete that waited for a save lets the requests behind it on the connection go once it runs.
/// Held behind it, they would wait until it gives up waiting and says that the delete goes on.
#[test]
fn a_delete_that_waited_for_a_save_lets_the_requests_behind_it_go() {
    let rig = Rig::with_environment(&[("SOYEHT_TEST_SLOW_DISK_MS", "300")]);
    let mut asker = rig.client();
    let (_, workspace) = project_with_a_folder(&rig, &mut asker);
    let opened = asker.open_file(&workspace, "big/inside.txt");
    asker.type_text(&opened, 0, "zero ");

    let gate = Gate::close(&rig, "project.entry.delete");
    let delete = asker.send(
        "project.entry.delete",
        deletion(&workspace, "big", "delete"),
    );
    asker.call("engine.status", json!({}));
    gate.wait_for(1);
    drop(gate);

    let reply = asker.wait(delete);
    assert_eq!(reply["result"]["outcome"], "deleted", "{reply}");
}

/// While a folder is being deleted, the connection that asked goes on, the same request sent again
/// gets the same answer, and every other change of that path is refused at once and does nothing.
#[test]
fn a_folder_being_deleted_is_changed_by_nobody_else() {
    let rig = Rig::new();
    let (mut asker, mut other) = (rig.client(), rig.client());
    let (project, workspace) = project_with_a_folder(&rig, &mut asker);
    fs::write(project.join("beside.txt"), "two\n").unwrap();

    let gate = Gate::close(&rig, "project.entry.delete");
    let first = asker.send("project.entry.delete", deletion(&workspace, "big", "same"));
    gate.wait_for(1);
    let again = asker.send("project.entry.delete", deletion(&workspace, "big", "same"));
    asker.call("engine.status", json!({}));

    let create = |path: &str| {
        json!({"workspaceId":workspace,"path":path,"kind":"file",
            "idempotencyKey":Uuid::new_v4().to_string()})
    };
    let rename = |from: &str, to: &str| {
        json!({"workspaceId":workspace,"from":from,"to":to,
            "idempotencyKey":Uuid::new_v4().to_string()})
    };
    for (method, params) in [
        ("project.entry.delete", deletion(&workspace, "big", "other")),
        (
            "project.entry.delete",
            deletion(&workspace, "big/deep", "in"),
        ),
        ("project.entry.create", create("big/new.txt")),
        ("project.entry.rename", rename("big", "moved")),
        (
            "project.entry.rename",
            rename("beside.txt", "big/beside.txt"),
        ),
        // The same folder, on a disk that does not tell letter case apart.
        (
            "project.entry.rename",
            rename("beside.txt", "Big/beside.txt"),
        ),
    ] {
        let (kind, message) = refusal(&mut other, method, params.clone());
        assert_eq!(kind, "stale_version", "{method} {params}: {message}");
        assert!(message.contains("big is being deleted"), "{message}");
    }
    let (kind, _) = refusal(
        &mut asker,
        "project.entry.delete",
        deletion(&workspace, "beside.txt", "same"),
    );
    assert_eq!(kind, "idempotency_conflict");
    other.call("project.entry.create", create("free.txt"));
    assert_eq!(gate.holding(), 1, "a second delete was started");
    drop(gate);

    let replies = [asker.wait(first), asker.wait(again)];
    assert_eq!(replies[0]["result"]["outcome"], "deleted", "{replies:?}");
    assert_eq!(replies[0]["result"], replies[1]["result"]);
    assert!(!project.join("big").exists());
    assert_eq!(
        fs::read_to_string(project.join("beside.txt")).unwrap(),
        "two\n"
    );
}

/// The delete belongs to the engine: the client that asked for it leaves, and the others see the
/// folder lose its entries, then the tab close and the folder go.
#[test]
fn a_delete_ends_after_the_client_that_asked_for_it_has_left() {
    let rig = Rig::new();
    let (mut asker, mut other) = (rig.client(), rig.subscribed_client());
    let (project, workspace) = project_with_a_folder(&rig, &mut asker);
    let pane = asker.open_file(&workspace, "big/inside.txt")["pane"]["paneId"].clone();
    other.call(
        "project.tree.watch",
        json!({"workspaceId":workspace,"paths":["","big"]}),
    );

    let gate = Gate::close(&rig, "project.entry.delete");
    asker.send("project.entry.delete", deletion(&workspace, "big", "left"));
    gate.wait_for(1);
    drop(asker);
    // One entry goes first, as it does while a long delete runs.
    fs::remove_file(project.join("big/inside.txt")).unwrap();
    let reported = |folder: &'static str| {
        move |event: &Value| event["paths"].as_array().unwrap().contains(&json!(folder))
    };
    other.wait_for_notification("project.tree_changed", reported("big"));
    assert!(other.notifications("pane.closed").is_empty());
    assert_eq!(gate.holding(), 1);
    drop(gate);

    let closed = other.wait_for_notification("pane.closed", |event| event["paneId"] == pane);
    assert_eq!(closed["workspaceId"], workspace.as_str());
    other.wait_for_notification("project.tree_changed", reported(""));
    assert!(!project.join("big").exists());
    // The answer was stored: the same request from this person's other client is answered with it.
    let reply = other.call("project.entry.delete", deletion(&workspace, "big", "left"));
    assert_eq!(reply["outcome"], "deleted");
}
