//! The rendered view of a harness that keeps its conversation in a server (OpenCode, contract
//! 28), through the running engine: the pane is started with a session id Soyeht chose, the
//! program Soyeht launched lists that session, the view follows it, and nothing is listed once
//! the pane's process is gone. A script stands in for the program: it runs as the pane's harness
//! and answers `api` from a page the test writes. No server and no login is needed.

use super::terminal_sender::create_terminal_with;
use super::*;

/// What the script answers `api` with, and where it records each call.
struct FakeOpenCode {
    page: PathBuf,
    calls: PathBuf,
    session: PathBuf,
    /// The login session's variables the script had as the pane's harness, and as the listing.
    started_with: PathBuf,
    listed_with: PathBuf,
}

impl FakeOpenCode {
    fn install(rig: &Rig) -> Self {
        let fake = Self {
            page: rig.path.join("opencode-page.json"),
            calls: rig.path.join("opencode-calls"),
            session: rig.path.join("opencode-session"),
            started_with: rig.path.join("opencode-started-with"),
            listed_with: rig.path.join("opencode-listed-with"),
        };
        write_script(
            &rig.path.join("bin/opencode"),
            &format!(
                // With no page yet the server has no such session, which it says as HTTP 404.
                "#!/bin/sh\n\
                 session=\"$XDG_RUNTIME_DIR $SSH_AUTH_SOCK $WAYLAND_DISPLAY $API_TOKEN\"\n\
                 case \"$1\" in\n\
                 --version) echo stand-in; exit 0;;\n\
                 api) echo \"$session\" > '{listed_with}'\n\
                      echo \"$*\" >> '{calls}'\n\
                      if [ -f '{page}' ]; then cat '{page}'; exit 0; fi\n\
                      echo 'HTTP 404 Not Found' >&2; exit 1;;\n\
                 --session) echo \"$session\" > '{started_with}'\n\
                      printf '%s' \"$2\" > '{session}';;\n\
                 esac\n\
                 while IFS= read -r line; do [ \"$line\" = quit ] && exit 0; echo \"$line\"; done\n",
                calls = fake.calls.display(),
                page = fake.page.display(),
                session = fake.session.display(),
                started_with = fake.started_with.display(),
                listed_with = fake.listed_with.display(),
            ),
        );
        fake
    }

    /// Writes the server's page: the messages, given oldest first, listed newest first.
    fn say(&self, oldest_first: &[Value]) {
        let newest_first: Vec<&Value> = oldest_first.iter().rev().collect();
        // Renamed into place, so a listing never reads half a page.
        let part = self.page.with_extension("part");
        fs::write(
            &part,
            json!({"data": newest_first, "cursor": {}}).to_string(),
        )
        .unwrap();
        fs::rename(part, &self.page).unwrap();
    }

    fn calls(&self) -> Vec<String> {
        fs::read_to_string(&self.calls)
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }
}

fn message(id: &str, text: &str) -> Value {
    json!({"id":id,"type":"user","text":text,"time":{"created":1}})
}

#[test]
fn an_opencode_pane_is_listed_by_its_own_program_until_its_process_ends() {
    let rig = Rig::with_own_search_path();
    let fake = FakeOpenCode::install(&rig);
    let mut client = rig.client();
    let workspace = create_workspace(&mut client, "OpenCode", &rig.path, "served-workspace");
    let pane = create_terminal_with(
        &mut client,
        &workspace,
        "served-pane",
        Some("registry.opencode"),
    );
    let read = |client: &mut Client| client.call("pane.view.read", json!({"paneId":pane}));
    // The harness draws as its conversation grows, and output is what has it listed again.
    let draw = |client: &mut Client, line: &str| {
        client.call(
            "pane.input",
            json!({"paneId":pane,"bytes":STANDARD.encode(format!("{line}\n")),
                "idempotencyKey":format!("served-{line}")}),
        )
    };
    // The session is not in the server until the harness makes it.
    let page = read(&mut client);
    assert_eq!(page["state"], "pending", "{page}");
    assert_eq!(page["harness"], "registry.opencode");

    fake.say(&[message("msg_1", "hello")]);
    draw(&mut client, "first");
    wait_until("the conversation was not listed", || {
        read(&mut client)["state"] == "live"
    });
    let page = read(&mut client);
    assert_eq!(page["items"][0]["text"], "hello", "{page}");
    // The session listed is the one the pane's program was started with.
    wait_until("the harness did not start", || fake.session.exists());
    let chosen = fs::read_to_string(&fake.session).unwrap();
    let calls = fake.calls();
    assert_eq!(
        calls[0],
        format!("api GET /api/session/{chosen}/message?limit=30&order=desc")
    );

    fake.say(&[message("msg_1", "hello"), message("msg_2", "again")]);
    draw(&mut client, "second");
    wait_until("the new message was not followed", || {
        read(&mut client)["items"]
            .as_array()
            .is_some_and(|items| items.len() == 2)
    });

    // The harness ends: what was read stays, and the program is not run again, which would start
    // the person's background service.
    draw(&mut client, "quit");
    wait_until("the pane's process did not end", || {
        client.pane(&pane)["state"] == "dead"
    });
    // A listing that was running when the process ended still records its call.
    let mut last = (fake.calls().len(), Instant::now());
    wait_until("the listings did not stop", || {
        let calls = fake.calls().len();
        if calls != last.0 {
            last = (calls, Instant::now());
        }
        last.1.elapsed() >= Duration::from_secs(1)
    });
    let before = last.0;
    fake.say(&[message("msg_1", "hello"), message("msg_3", "after the end")]);
    for _ in 0..5 {
        thread::sleep(Duration::from_millis(600));
        let page = read(&mut client);
        assert_eq!(page["items"][1]["text"], "again", "{page}");
    }
    assert_eq!(fake.calls().len(), before);
}

/// A listing starts the person's background service when it is not running, so the program has the
/// login session the pane has (ADR 0210), and like the pane nothing else the user manager holds.
#[cfg(target_os = "linux")]
#[test]
fn the_program_that_lists_a_pane_has_the_login_session_of_the_pane() {
    let session = "/session/run /session/agent wayland-7 \n";
    // The manager has one second to answer the supervisor and one to answer the engine, which a
    // loaded machine can miss: both then use their own values, and the whole scenario is run again.
    let mut given = [String::new(), String::new()];
    for _ in 0..5 {
        given = session_of_a_pane_and_its_listing();
        // The token is not of the session, whoever answered.
        assert!(!given.concat().contains("secret"), "{given:?}");
        if given == [session, session] {
            break;
        }
    }
    assert_eq!(given, [session, session]);
}

/// What the script had as the harness of a new pane and as the program that listed it, in an engine
/// and a supervisor of their own. A stand-in for `systemctl` says what the login session is.
#[cfg(target_os = "linux")]
fn session_of_a_pane_and_its_listing() -> [String; 2] {
    let rig = Rig::with_own_search_path();
    let fake = FakeOpenCode::install(&rig);
    write_script(
        &rig.path.join("bin/systemctl"),
        "#!/bin/sh\n\
         [ \"$*\" = '--user show-environment' ] || exit 1\n\
         echo XDG_RUNTIME_DIR=/session/run\n\
         echo SSH_AUTH_SOCK=/session/agent\n\
         echo WAYLAND_DISPLAY=wayland-7\n\
         echo API_TOKEN=secret\n",
    );
    let mut client = rig.client();
    let workspace = create_workspace(&mut client, "Session", &rig.path, "session-workspace");
    let harness = Some("registry.opencode");
    let pane = create_terminal_with(&mut client, &workspace, "session-pane", harness);
    // Each is written before the file that is waited for here.
    wait_until("the conversation was not listed", || {
        client.call("pane.view.read", json!({"paneId":pane}));
        fake.session.exists() && !fake.calls().is_empty()
    });
    [&fake.started_with, &fake.listed_with].map(|file| fs::read_to_string(file).unwrap())
}
