//! `soyeht device revoke` (contract 22, section 3), the program itself against the real engine: what
//! it takes from a paired device, what it leaves running, and what it changes when it is refused.
use super::attack_pairing::{connected_device, devices, kind, pair_device};
use super::attack_pairing_code::{Local, paired_phone, persons_code_rig, phone_pane};
use super::terminal_sender::{soyeht, stderr};
use super::*;
use soyeht_engine::test_hooks::FIXTURE_PHONE_NODE;
use soyeht_store::pairing_nodes;

/// The ids of the panes in `field` of what the command printed.
fn ids<'a>(report: &'a Value, field: &str) -> Vec<&'a str> {
    let panes = report[field].as_array();
    let panes = panes.unwrap_or_else(|| panic!("no {field}: {report}"));
    panes
        .iter()
        .map(|pane| pane["paneId"].as_str().unwrap())
        .collect()
}

/// What `soyeht device revoke ARGS` printed; it has to have worked.
fn revoke(rig: &Rig, args: &[&str]) -> Value {
    let output = soyeht(rig, None, &[&["device", "revoke"], args].concat());
    assert!(output.status.success(), "{args:?}: {}", stderr(&output));
    serde_json::from_slice(&output.stdout).unwrap()
}

/// What it said on standard error; it has to have failed and printed no answer.
fn refused(rig: &Rig, args: &[&str]) -> String {
    let output = soyeht(rig, None, &[&["device", "revoke"], args].concat());
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    stderr(&output)
}

fn open_panes(local: &mut Local) -> Vec<String> {
    let parts = local.client.snapshot().1;
    let panes = parts.iter().filter(|part| part["section"] == "panes");
    panes
        .flat_map(|part| part["data"].as_array().unwrap().clone())
        .map(|pane| pane["paneId"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn the_command_revokes_the_device_and_closes_its_panes_only_when_asked() {
    let rig = persons_code_rig();
    let mut local = Local::new(&rig);
    let (workspace, own) = local.client.create(&rig);
    let mut paired = paired_phone(&mut local, 51);
    let first = phone_pane(&mut paired.phone, &workspace, "first");
    let second = phone_pane(&mut paired.phone, &workspace, "second");
    let device = paired.device.as_str();

    // Its panes are named and keep running: the revocation stops the device, not its work.
    let report = revoke(&rig, &[device]);
    assert_eq!(report["device"]["deviceId"], device, "{report}");
    assert_eq!(report["device"]["name"], "Test phone", "{report}");
    assert_eq!(report["device"]["revoked"], true, "{report}");
    assert_eq!(ids(&report, "openPanes"), [&first, &second], "{report}");
    let note = report["note"].as_str().unwrap();
    assert!(note.contains("keep running"), "{note}");
    assert!(report.get("closedPanes").is_none(), "{report}");
    let open = open_panes(&mut local);
    assert!(open.contains(&first) && open.contains(&second), "{open:?}");

    // The device is out: a new connection of its own is refused.
    assert_eq!(kind(&paired.hello_again()), "unauthorized");
    assert_eq!(devices(&mut local.client), 0);

    // Say it was revoked long ago, so that a second revocation would show as a later time.
    let mut store = Store::open(&rig.path).unwrap();
    let long_ago = 1_000;
    let aged = store.mutate("test", "age", "age", |change| {
        pairing_nodes::mark_revoked(change, device, long_ago)?;
        Ok((json!({}), vec![]))
    });
    aged.unwrap();

    // Run again to close them: the person's own pane stays.
    let report = revoke(&rig, &[device, "--close-panes"]);
    assert_eq!(ids(&report, "closedPanes"), [&first, &second], "{report}");
    assert!(ids(&report, "openPanes").is_empty(), "{report}");
    assert!(report.get("note").is_none(), "{report}");
    assert_eq!(open_panes(&mut local), [own]);
    // The day its node is refused still ends when it did, and nobody was told a second time.
    let uses = pairing_nodes::uses_of(&store, FIXTURE_PHONE_NODE).unwrap();
    assert_eq!(uses.len(), 1);
    assert_eq!(uses[0].revoked_unix, Some(long_ago));
    let told = rig.database_probe().event_count("device.revoked").unwrap();
    assert_eq!(told, 1);
}

#[test]
fn the_command_changes_nothing_for_an_unknown_device_or_an_unknown_option() {
    let rig = persons_code_rig();
    let mut local = Local::new(&rig);
    let (workspace, _) = local.client.create(&rig);
    let mut paired = paired_phone(&mut local, 53);
    let pane = phone_pane(&mut paired.phone, &workspace, "kept");
    let device = paired.device.clone();
    let unknown = refused(&rig, &["nobody", "--close-panes"]);
    assert!(unknown.contains("Device not found"), "{unknown}");
    // It names no other device.
    assert!(!unknown.contains(&device) && !unknown.contains("Test phone"));
    let forgotten = refused(&rig, &["--close-panes"]);
    assert!(forgotten.contains("needs the id"), "{forgotten}");
    let option = refused(&rig, &[&device, "--close-pane"]);
    assert!(option.contains("--close-panes"), "{option}");
    assert_eq!(devices(&mut local.client), 1);
    assert!(open_panes(&mut local).contains(&pane));
    let welcome = paired.hello_again();
    assert!(welcome.get("error").is_none(), "{welcome}");
}

/// Where only the signed app may revoke (a Mac), the command is a program like any other.
#[test]
fn the_command_prints_the_engines_refusal_where_only_the_app_may_revoke() {
    let rig = Rig::new();
    let mut paired = pair_device(&rig, 54);
    let mut phone = connected_device(&paired);
    let (workspace, _) = paired.window.local.create(&rig);
    let pane = phone_pane(&mut phone, &workspace, "kept");
    // The test program stops standing for the app: what connects now is a shell.
    fs::remove_file(rig.path.join("test-attest-local-ui")).unwrap();
    let params = json!({"deviceId":paired.device,"idempotencyKey":"shell"});
    let answer = rig.client().request("device.revoke", params);
    assert_eq!(kind(&answer), "forbidden_role", "{answer}");
    let said = refused(&rig, &[&paired.device, "--close-panes"]);
    let words = answer["error"]["message"].as_str().unwrap();
    assert!(said.contains(words), "{said}");
    assert_eq!(devices(&mut paired.window.local), 1);
    assert!(paired.window.local.pane(&pane)["paneId"].is_string());
}
