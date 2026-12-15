//! An installed `agy` is the built-in Antigravity harness: found on the launch `PATH`, started as
//! `agy acp` with nothing to download, and its terminal sign-in is `agy acp --login` (ADR 0192).

use super::*;

/// A fake `agy`: it records its arguments, answers `acp` with the fake agent (which needs a sign-in)
/// and runs the fake agent as the sign-in program with the arguments that follow `acp`.
fn install_fake_agy(rig: &Rig, arguments_seen: &Path) {
    write_script(
        &rig.path.join("bin/agy"),
        &format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{log}'\n[ \"$1\" = acp ] || exit 64\nshift\n\
             if [ \"$#\" -eq 0 ]; then exec '{fake}' --state-dir '{state}' --require-login; fi\n\
             exec '{fake}' \"$@\"\n",
            log = arguments_seen.display(),
            fake = sibling_binary("soyeht-fake-acp").display(),
            state = rig.path.join("native").display(),
        ),
    );
}

fn listed(client: &mut Client, harness: &str) -> Option<Value> {
    let page = client.call("harness.list", json!({"limit":64,"rescan":true}));
    page["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == harness)
        .cloned()
}

#[test]
fn an_installed_agy_is_listed_as_antigravity_and_starts_as_agy_acp_up_to_its_sign_in() {
    let rig = Rig::with_own_search_path();
    let seen = rig.path.join("agy-arguments");
    let mut client = rig.client();

    // Listed whether or not this machine has an `agy` (a developer's own may be in `~/.local/bin`,
    // which the entry searches after the launch `PATH`); the rig's fake comes first.
    let before = listed(&mut client, "registry.antigravity-acp").unwrap();
    assert_eq!(before["name"], "Antigravity");
    // The Gemini command line is an ordinary entry that no picker offers.
    assert!(listed(&mut client, "registry.gemini").is_none());

    install_fake_agy(&rig, &seen);
    let found = listed(&mut client, "registry.antigravity-acp").unwrap();
    assert_eq!(found["installed"], true);
    assert_eq!(found["available"], true);
    assert_eq!(found["setupState"], "not_checked");
    assert!(found["package"].is_null(), "nothing to download: {found}");

    let repository = rig.path.join("repository");
    fs::create_dir(&repository).unwrap();
    let workspace = create_workspace(&mut client, "Repository", &repository, "agy-workspace");
    let pane = client.call(
        "pane.create",
        json!({"workspaceId":workspace,"mode":"agent","harness":"registry.antigravity-acp",
            "idempotencyKey":"agy-pane"}),
    )["paneId"]
        .as_str()
        .unwrap()
        .to_owned();
    wait_until("the agent asks for sign-in", || {
        client.pane(&pane)["phrase"] == "Sign-in required"
    });
    assert_eq!(client.pane(&pane)["name"], "Antigravity");
    let started = fs::read_to_string(&seen).unwrap();
    assert_eq!(started.lines().next(), Some("acp"), "{started}");
    let methods = &client.pane(&pane)["agent"]["authMethods"];
    assert_eq!(methods[0]["id"], "login");

    // The sign-in terminal runs the same program: `agy acp`, then the method's own arguments.
    native_login_fixture(&rig);
    let terminal = client.call(
        "pane.auth.start",
        json!({"paneId":pane,"authMethodId":"login","idempotencyKey":"agy-login"}),
    )["terminalPaneId"]
        .as_str()
        .unwrap()
        .to_owned();
    wait_until("the sign-in terminal starts agy", || {
        fs::read_to_string(&seen).is_ok_and(|text| {
            text.lines().any(|line| {
                line == format!(
                    "acp --state-dir {} --login",
                    rig.path.join("native").display()
                )
            })
        })
    });
    assert_ne!(terminal, pane);
    client.call(
        "pane.auth.cancel",
        json!({"paneId":pane,"idempotencyKey":"agy-login-cancel"}),
    );
}

/// What the fake agent's login needs to run: it listens until the browser would redirect.
fn native_login_fixture(rig: &Rig) {
    let native = rig.path.join("native");
    fs::create_dir_all(&native).unwrap();
    fs::write(native.join("login.listen"), b"fixture").unwrap();
    fs::write(native.join("login.account"), "account-a").unwrap();
}
