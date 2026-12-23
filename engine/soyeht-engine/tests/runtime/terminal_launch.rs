//! A terminal pane started with each harness (contract 28, section 3): Soyeht gives the program
//! what makes it tell its session, and what the program would run from its hook reaches the pane.
//!
//! A program of the test stands in for each harness: it records its arguments and the environment
//! Soyeht started it with, and waits. The test reads from those what the real harness reads (its
//! hook file, its plugin, its log path) and runs the command line the harness would run from its
//! hook, with the payload the harness sends (ADR 0194, "How each harness tells its session"), in
//! the environment the pane's process has. The hook payloads are the ones the real programs were
//! seen to send; no program here needs a login.

use super::rendered_view_questions::question_of;
use super::terminal_sender::{
    create_terminal_with, exchange, soyeht, soyeht_command, stderr, tool_names,
};
use super::*;
use soyeht_protocol::handshake::PANE_BINDING_ENV;

const SESSION: &str = "0190aaaa-bbbb-cccc-dddd-eeeeffff0001";

/// What the stand-in for `program` recorded.
struct Started {
    args: Vec<String>,
    binding: String,
    env: String,
}

/// Starts a terminal pane with `harness`, whose program is the stand-in `program`.
fn start(rig: &Rig, client: &mut Client, harness: &str, program: &str) -> (String, Started) {
    let file = rig.path.join("bin").join(program);
    start_installed(rig, client, harness, program, &file)
}

/// As [`start`], with the stand-in written to `file`, where the command `program` leads.
fn start_installed(
    rig: &Rig,
    client: &mut Client,
    harness: &str,
    program: &str,
    file: &Path,
) -> (String, Started) {
    let record = rig.path.join(format!("{program}-launch"));
    write_script(
        file,
        &format!(
            // The engine runs a harness with `--version` to learn it is there, and that run must
            // not write over what the start of the pane recorded.
            "#!/bin/sh\ncase \"$1\" in --version) echo stand-in; exit 0;; esac\n\
             {{ for a in \"$@\"; do printf '%s\\n' \"$a\"; done; }} > '{0}.args'\n\
             printf '%s' \"$SOYEHT_PANE_BINDING\" > '{0}.binding'\n\
             printf '%s' \"$GEMINI_CLI_SYSTEM_DEFAULTS_PATH\" > '{0}.env'\n\
             [ -f '{0}.screen' ] && cat '{0}.screen'\n\
             : > '{0}.done'\nwhile IFS= read -r line; do :; done\n",
            record.display()
        ),
    );
    let workspace = create_workspace(client, program, &rig.path, &format!("{program}-workspace"));
    let pane = create_terminal_with(
        client,
        &workspace,
        &format!("{program}-pane"),
        Some(harness),
    );
    let done = record.with_extension("done");
    wait_until("the harness program did not start", || done.exists());
    let read = |extension: &str| fs::read_to_string(record.with_extension(extension)).unwrap();
    let started = Started {
        args: read("args").lines().map(str::to_owned).collect(),
        binding: read("binding"),
        env: read("env"),
    };
    (pane, started)
}

/// The stand-in for `program` draws `dialog` as it starts, as the harness's screen would.
fn show_at_start(rig: &Rig, program: &str, dialog: &str) {
    let screen = rig.path.join(format!("{program}-launch.screen"));
    fs::write(screen, format!("\u{1b}[2J\u{1b}[H{dialog}")).unwrap();
}

/// The text after `--flag` in the arguments.
fn after<'a>(started: &'a Started, flag: &str) -> &'a str {
    let position = started
        .args
        .iter()
        .position(|arg| arg == flag)
        .unwrap_or_else(|| panic!("no {flag} in {:?}", started.args));
    &started.args[position + 1]
}

/// Starts the Soyeht server a harness was given (`command` and `args`) as the harness does, with
/// the pane's binding, and checks that it speaks for the pane: it connects, offers the tools that
/// list and message the other panes, and lists them.
fn assert_offers_the_pane_tools(command: &str, args: &[String], binding: &str) {
    let server = Command::new(command)
        .args(args)
        .env_clear()
        .env(PANE_BINDING_ENV, binding)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let request = |id: u32, method: &str, params: Value| json!({"jsonrpc":"2.0","id":id,"method":method,"params":params});
    let replies = exchange(
        server,
        &[
            request(1, "initialize", json!({})),
            request(2, "tools/list", json!({})),
            request(
                3,
                "tools/call",
                json!({"name":"list_agents","arguments":{}}),
            ),
        ],
    );
    assert_eq!(tool_names(&replies[1]), ["list_agents", "message_agent"]);
    assert_eq!(replies[2]["result"]["isError"], false, "{}", replies[2]);
}

/// Runs `line`, the command a harness's hook runs, with `payload` on its standard input and the
/// environment of the pane's process.
fn run_hook(rig: &Rig, started: &Started, line: &str, payload: &Value) -> std::process::Output {
    let input = rig.path.join("launch-payload.json");
    fs::write(&input, payload.to_string()).unwrap();
    Command::new("sh")
        .args(["-c", line])
        .env_clear()
        .env(PANE_BINDING_ENV, &started.binding)
        .stdin(fs::File::open(&input).unwrap())
        .output()
        .unwrap()
}

/// What `pane.view.read` says of the pane once the hook ran: the harness its view is of, or
/// `None` while the engine knows no record (`unbound`).
fn bound_harness(client: &mut Client, pane: &str) -> Option<String> {
    let page = client.call("pane.view.read", json!({"paneId":pane}));
    (page["state"] != "unbound").then(|| page["harness"].as_str().unwrap().to_owned())
}

/// Checks that a hook that ran took: the pane is bound to `harness` when the engine can render
/// its record, and the hook ended quietly in every case.
fn assert_told(
    rig: &Rig,
    client: &mut Client,
    pane: &str,
    harness: &str,
    said: std::process::Output,
) {
    assert!(said.status.success(), "{}", stderr(&said));
    assert_eq!(
        serde_json::from_slice::<Value>(&said.stdout).unwrap(),
        json!({})
    );
    let renders = soyeht_transcript::harness(harness).is_some();
    assert_eq!(
        bound_harness(client, pane).as_deref(),
        renders.then_some(harness),
        "{}",
        rig.path.display()
    );
}

#[test]
fn claude_is_given_the_session_id_and_the_hook_in_its_arguments() {
    let rig = Rig::with_own_search_path();
    let mut client = rig.client();
    show_at_start(
        &rig,
        "claude",
        include_str!(
            "../../../soyeht-transcript/tests/fixtures/claude/screens/command-60-columns.txt"
        ),
    );
    let (pane, started) = start(&rig, &mut client, "registry.claude-acp", "claude");
    // With no name given, the pane is named after the harness as the pickers name it.
    assert_eq!(client.pane(&pane)["name"], "Claude Terminal");
    let settings: Value = serde_json::from_str(after(&started, "--settings")).unwrap();
    let hook = &settings["hooks"]["SessionStart"][0]["hooks"][0];
    assert_eq!(hook["args"][2], "__session-hook");
    assert_eq!(hook["args"][3], "registry.claude-acp");
    // Its dialog events tell the same command, beside the hook of the experiment.
    let asking = &settings["hooks"]["PermissionRequest"][0]["hooks"][1];
    assert_eq!(asking["args"][2], "__session-hook");
    // Its Soyeht server, for this launch, reads the pane's binding from the environment it inherits.
    let servers: Value = serde_json::from_str(after(&started, "--mcp-config")).unwrap();
    let server = &servers["mcpServers"]["soyeht-workspace"];
    let server_args: Vec<String> = serde_json::from_value(server["args"].clone()).unwrap();
    assert_offers_the_pane_tools(
        server["command"].as_str().unwrap(),
        &server_args,
        &started.binding,
    );
    let chosen = after(&started, "--session-id");
    assert!(chosen.len() == 36 && soyeht_transcript::is_session_id(chosen));
    // The id Soyeht chose is the pane's record before the harness says a word.
    assert_eq!(
        bound_harness(&mut client, &pane).as_deref(),
        Some("registry.claude-acp")
    );
    // What it sends when its dialog is shown (read from the program's own hook): the phone gets
    // the keys of that dialog, and the hook that says the tool ran settles it.
    let words: Vec<&str> = asking["args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|arg| arg.as_str().unwrap())
        .collect();
    let line = format!(
        "'{}' '{}'",
        asking["command"].as_str().unwrap(),
        words.join("' '")
    );
    let run = |payload: Value| {
        let said = run_hook(&rig, &started, &line, &payload);
        assert!(said.status.success(), "{}", stderr(&said));
    };
    run(
        json!({"session_id":chosen,"hook_event_name":"PermissionRequest","permission_mode":"default",
        "tool_name":"Bash","tool_input":{"command":"touch ./probe-file","description":"probe"},
        "permission_suggestions":[{"type":"setMode","mode":"acceptEdits","destination":"session"}]}),
    );
    offered_once_shown(&mut client, &pane, &["1", "\u{1b}"]);
    run(
        json!({"session_id":chosen,"hook_event_name":"PostToolUse","tool_name":"Bash",
        "tool_input":{"command":"touch ./probe-file","description":"probe"},"tool_use_id":"toolu_01"}),
    );
    assert!(question_options(&mut client, &pane).is_empty());
}

/// `harness.list` says which harnesses a terminal pane can start (`startsInTerminal`): the ones
/// the engine has a way to start whose own program it finds. A client offers only those.
#[cfg(unix)]
#[test]
fn the_catalogue_says_which_harnesses_a_terminal_can_start() {
    let rig = Rig::with_own_search_path();
    let mut client = rig.client();
    write_script(&rig.path.join("bin").join("claude"), "#!/bin/sh\nexit 0\n");
    // Codex's adapter is a package a runner starts; a terminal needs the program itself.
    write_script(&rig.path.join("bin").join("npx"), "#!/bin/sh\nexit 0\n");
    let listed = client.call("harness.list", json!({"rescan":true}))["items"].clone();
    let says = |id: &str| {
        let item = listed
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["id"] == id)
            .unwrap_or_else(|| panic!("no {id} in {listed}"));
        (item["available"].clone(), item["startsInTerminal"].clone())
    };
    assert_eq!(says("registry.claude-acp"), (json!(true), json!(true)));
    assert_eq!(says("registry.codex-acp"), (json!(true), json!(false)));
    assert_eq!(says("registry.opencode"), (json!(false), json!(false)));
}

/// The command line the `-c` override of `event` gives Codex as its hook.
fn codex_line(started: &Started, event: &str) -> String {
    let prefix = format!("hooks.{event}=[{{hooks=[{{type=\"command\",command=\"");
    let suffix = "\"}]}]";
    started
        .args
        .iter()
        .find_map(|arg| arg.strip_prefix(&prefix)?.strip_suffix(suffix))
        .unwrap_or_else(|| panic!("no hook for {event}: {:?}", started.args))
        .replace("\\\"", "\"")
        .replace("\\\\", "\\")
}

/// Waits for the answers of the question shown: they come once the screen shows its dialog.
fn offered_once_shown(client: &mut Client, pane: &str, keys: &[&str]) {
    wait_until("the answers were not offered", || {
        question_options(client, pane) == keys
    });
}

/// The question a hook told, as the phone reads it: the keys of the newest `permission_request`.
fn question_options(client: &mut Client, pane: &str) -> Vec<String> {
    let item = question_of(client, pane).expect("no question was shown");
    let item: soyeht_protocol::RenderedItem = serde_json::from_value(item).unwrap();
    let options = item.options.unwrap_or_default();
    options.into_iter().map(|option| option.option_id).collect()
}

#[test]
fn codex_is_given_its_hooks_for_its_launch_only() {
    let rig = Rig::with_own_search_path();
    let mut client = rig.client();
    show_at_start(
        &rig,
        "codex",
        include_str!(
            "../../../soyeht-transcript/tests/fixtures/codex/screens/command-60-columns.txt"
        ),
    );
    let (pane, started) = start(&rig, &mut client, "registry.codex-acp", "codex");
    assert_eq!(started.args[0], "-c");
    let line = codex_line(&started, "SessionStart");
    assert!(line.contains("__session-hook") && line.ends_with("registry.codex-acp'"));
    // One override for each event and three for its Soyeht server, and nothing of the person's own
    // configuration is written.
    assert_eq!(started.args.len(), 16);
    let server = |key: &str| {
        let prefix = format!("mcp_servers.soyeht-workspace.{key}=");
        started
            .args
            .iter()
            .find_map(|arg| arg.strip_prefix(&prefix))
            .unwrap_or_else(|| panic!("no {key} in {:?}", started.args))
    };
    // The one variable Codex is told to hand to the server, which it gives no other.
    assert_eq!(server("env_vars"), format!("['{PANE_BINDING_ENV}']"));
    let server_args: Vec<String> = server("args")
        .trim_matches(['[', ']'])
        .split(',')
        .map(|arg| arg.trim_matches('\'').to_owned())
        .collect();
    assert_eq!(server_args, ["--data-dir", rig.path.to_str().unwrap()]);
    assert_offers_the_pane_tools(
        server("command").trim_matches('\''),
        &server_args,
        &started.binding,
    );
    assert_eq!(bound_harness(&mut client, &pane), None);
    // What Codex sends at the first prompt of a session, with the path of its record.
    let payload = json!({"session_id":SESSION,"transcript_path":null,"cwd":"/w",
        "hook_event_name":"SessionStart","model":"m","permission_mode":"default","source":"startup"});
    let said = run_hook(&rig, &started, &line, &payload);
    assert_told(&rig, &mut client, &pane, "registry.codex-acp", said);
    // What it sends when its dialog is shown (read from the program's own hook): the phone gets
    // the keys of that dialog.
    let ask = json!({"session_id":SESSION,"turn_id":"t","transcript_path":null,"cwd":"/w",
        "hook_event_name":"PermissionRequest","model":"m","permission_mode":"default",
        "tool_name":"Bash","tool_input":{"command":"touch ./probe-file","description":"probe"}});
    let said = run_hook(
        &rig,
        &started,
        &codex_line(&started, "PermissionRequest"),
        &ask,
    );
    assert!(said.status.success(), "{}", stderr(&said));
    offered_once_shown(&mut client, &pane, &["y", "\u{1b}"]);
    let over = json!({"session_id":SESSION,"hook_event_name":"PostToolUse","tool_name":"Bash",
        "tool_input":{"command":"touch ./probe-file","description":"probe"}});
    run_hook(&rig, &started, &codex_line(&started, "PostToolUse"), &over);
    assert!(question_options(&mut client, &pane).is_empty());
}

/// Gemini CLI of `release` as npm installs it: the command in the search path is a link to a file
/// of the package, whose manifest says the release. Returns that file.
#[cfg(unix)]
fn install_gemini(rig: &Rig, release: &str) -> PathBuf {
    let package = rig.path.join("npm/lib/node_modules/@google/gemini-cli");
    fs::create_dir_all(package.join("bundle")).unwrap();
    let manifest = json!({"name":"@google/gemini-cli","version":release});
    fs::write(package.join("package.json"), manifest.to_string()).unwrap();
    let file = package.join("bundle/gemini.js");
    fs::create_dir_all(rig.path.join("bin")).unwrap();
    std::os::unix::fs::symlink(&file, rig.path.join("bin/gemini")).unwrap();
    file
}

#[test]
fn gemini_before_0_60_reads_its_hook_from_the_system_defaults_file_the_environment_names() {
    let rig = Rig::with_own_search_path();
    let mut client = rig.client();
    // The program draws the dialog of the command it asks about, as the real one does.
    fs::write(
        rig.path.join("gemini-launch.screen"),
        include_str!("../../../soyeht-transcript/tests/fixtures/gemini/screens/one-60-columns.txt"),
    )
    .unwrap();
    let file = install_gemini(&rig, "0.46.0");
    let (pane, started) = start_installed(&rig, &mut client, "registry.gemini", "gemini", &file);
    // A machine that has Gemini defaults of its own is left alone: no hook, nothing replaced.
    let own = if cfg!(target_os = "macos") {
        "/Library/Application Support/GeminiCli/system-defaults.json"
    } else {
        "/etc/gemini-cli/system-defaults.json"
    };
    if Path::new(own).exists() {
        assert!(started.env.is_empty());
        return;
    }
    assert!(started.args.is_empty());
    let file = rig.path.join("harness-hooks/gemini-system-defaults.json");
    assert_eq!(started.env, file.to_string_lossy());
    let settings: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    let hook = &settings["hooks"]["SessionStart"][0]["hooks"][0];
    assert_eq!(hook["type"], "command");
    // Gemini's timeouts are milliseconds.
    assert_eq!(hook["timeout"], 5000);
    let payload = json!({"session_id":SESSION,"transcript_path":"","cwd":"/w",
        "hook_event_name":"SessionStart","timestamp":"2026-12-21T00:09:41.217Z","source":"startup"});
    let said = run_hook(&rig, &started, hook["command"].as_str().unwrap(), &payload);
    assert_told(&rig, &mut client, &pane, "registry.gemini", said);
    // What it sends when its dialog is shown (ADR 0194): the phone gets the keys of that dialog,
    // and the hook that says the tool ran settles it.
    let run = |event: &str, payload: Value| {
        let line = settings["hooks"][event][0]["hooks"][0]["command"]
            .as_str()
            .unwrap();
        let said = run_hook(&rig, &started, line, &payload);
        assert!(said.status.success(), "{}", stderr(&said));
    };
    run(
        "Notification",
        json!({"session_id":SESSION,"hook_event_name":"Notification",
        "notification_type":"ToolPermission","message":"m","details":{"type":"exec",
        "title":"Confirm Shell Command","command":"touch ./probe-file","rootCommand":"touch"}}),
    );
    // The answers come once no other question has followed and the screen shows this one.
    wait_until("the answers were not offered", || {
        question_options(&mut client, &pane) == ["1", "\u{1b}"]
    });
    run(
        "AfterTool",
        json!({"session_id":SESSION,"hook_event_name":"AfterTool",
        "tool_name":"run_shell_command","tool_input":{"command":"touch ./probe-file"}}),
    );
    assert!(question_options(&mut client, &pane).is_empty());
}

#[cfg(unix)]
#[test]
fn gemini_from_0_60_is_given_the_session_id_its_record_is_found_by_and_no_file() {
    let rig = Rig::with_own_search_path();
    let mut client = rig.client();
    let file = install_gemini(&rig, "0.74.1");
    let (pane, started) = start_installed(&rig, &mut client, "registry.gemini", "gemini", &file);
    assert_eq!(started.args.len(), 2, "{:?}", started.args);
    let chosen = after(&started, "--session-id");
    assert!(chosen.len() == 36 && soyeht_transcript::is_session_id(chosen));
    // No variable the program would warn about, and no file for it.
    assert!(started.env.is_empty());
    assert!(!rig.path.join("harness-hooks").exists());
    assert_eq!(
        bound_harness(&mut client, &pane).as_deref(),
        Some("registry.gemini")
    );
    // The record the program writes under that id, as it was seen to write it.
    let chats = rig.path.join("home/.gemini/tmp/project/chats");
    fs::create_dir_all(&chats).unwrap();
    let header = json!({"sessionId":chosen,"projectHash":"p","startTime":"2026-12-22T02:49:49.537Z",
        "lastUpdated":"2026-12-22T02:49:49.537Z","kind":"main"});
    let said = json!({"id":"m1","timestamp":"2026-12-22T02:49:58.114Z","type":"user",
        "content":[{"text":"say hello"}]});
    fs::write(
        chats.join(format!("session-2026-12-22T02-49-{}.jsonl", &chosen[..8])),
        format!("{header}\n{said}\n"),
    )
    .unwrap();
    wait_until("the record was not read", || {
        let page = client.call("pane.view.read", json!({"paneId":pane}));
        page["items"].to_string().contains("say hello")
    });
}

#[cfg(unix)]
#[test]
fn a_gemini_whose_release_cannot_be_told_starts_untold() {
    let rig = Rig::with_own_search_path();
    let mut client = rig.client();
    let (pane, started) = start(&rig, &mut client, "registry.gemini", "gemini");
    assert!(started.args.is_empty() && started.env.is_empty());
    assert_eq!(bound_harness(&mut client, &pane), None);
}

#[test]
fn cursor_loads_a_plugin_of_soyehts_own_for_its_launch_only() {
    let rig = Rig::with_own_search_path();
    let mut client = rig.client();
    let (pane, started) = start(&rig, &mut client, "registry.cursor", "cursor-agent");
    let plugin = Path::new(after(&started, "--plugin-dir"));
    assert_eq!(plugin, rig.path.join("harness-hooks/cursor-plugin"));
    assert!(plugin.join(".cursor-plugin/plugin.json").is_file());
    let hooks: Value =
        serde_json::from_slice(&fs::read(plugin.join("hooks/hooks.json")).unwrap()).unwrap();
    let line = hooks["hooks"]["sessionStart"][0]["command"]
        .as_str()
        .unwrap();
    // The chat's own id names Cursor's record, not the optional session id beside it.
    let payload = json!({"conversation_id":SESSION,"session_id":"another","generation_id":"g",
        "hook_event_name":"sessionStart","workspace_roots":["/w"],"cursor_version":"v"});
    let said = run_hook(&rig, &started, line, &payload);
    assert_told(&rig, &mut client, &pane, "registry.cursor", said);
}

#[test]
fn opencode_is_given_the_session_id_it_creates() {
    let rig = Rig::with_own_search_path();
    let mut client = rig.client();
    let (_, started) = start(&rig, &mut client, "registry.opencode", "opencode");
    assert_eq!(started.args.len(), 2);
    let chosen = after(&started, "--session");
    // The harness refuses an id that does not begin with `ses`.
    assert!(chosen.starts_with("ses_") && chosen.len() == 30, "{chosen}");
    assert!(soyeht_transcript::is_session_id(chosen));
}

#[test]
fn antigravity_writes_a_log_of_its_own_that_names_its_conversation_and_it_goes_with_the_pane() {
    let rig = Rig::with_own_search_path();
    let mut client = rig.client();
    let (pane, started) = start(&rig, &mut client, "registry.antigravity-acp", "agy");
    let log = PathBuf::from(after(&started, "--log-file"));
    assert_eq!(log.parent().unwrap(), rig.path.join("harness-logs"));
    assert_eq!(log.extension().unwrap(), "log");
    assert!(log.parent().unwrap().is_dir());
    // The program writes it; the pane's close takes it away.
    fs::write(&log, "ERROR: x server.go:1] Created conversation c1\n").unwrap();
    client.call(
        "pane.close",
        json!({"paneId":pane,"idempotencyKey":"close-agy"}),
    );
    wait_until("the log of a closed pane was not removed", || !log.exists());
}

/// `soyeht pane create --shell --harness` opens the terminal with the harness running in it, and
/// what the engine refuses (a harness it does not have, one whose program is not here) is the
/// command's error.
#[cfg(unix)]
#[test]
fn the_command_line_opens_a_terminal_that_runs_the_harness() {
    let rig = Rig::with_own_search_path();
    // The stand-in ends as a program the shell found by the harness's name, which is what the
    // engine reads the foreground of a terminal by.
    let native = rig.path.join("native-claude");
    fs::create_dir_all(&native).unwrap();
    symlink("/bin/sh", native.join("claude")).unwrap();
    write_script(
        &rig.path.join("bin").join("claude"),
        &format!(
            "#!/bin/sh\ncase \"$1\" in --version) echo stand-in; exit 0;; esac\n\
             PATH='{}':$PATH exec claude -c 'echo ready; while IFS= read -r line; do :; done'\n",
            native.display()
        ),
    );
    let folder = rig.path.to_str().unwrap();
    let create = |harness: &str| {
        let args = [
            "pane",
            "create",
            "--shell",
            "--harness",
            harness,
            "--cwd",
            folder,
        ];
        soyeht(&rig, None, &args)
    };
    for (harness, refusal) in [
        ("registry.nothing", "Harness is not configured"),
        ("registry.codex-acp", "no local terminal command"),
    ] {
        let refused = create(harness);
        assert!(!refused.status.success(), "{harness}");
        assert!(stderr(&refused).contains(refusal), "{}", stderr(&refused));
    }

    // The engine looks for the harness of a terminal while an app watches the panes.
    let mut client = rig.subscribed_client();
    let said = create("registry.claude-acp");
    assert!(said.status.success(), "{}", stderr(&said));
    let pane = serde_json::from_slice::<Value>(&said.stdout).unwrap()["paneId"]
        .as_str()
        .unwrap()
        .to_owned();
    wait_until("the pane was not reported as running the harness", || {
        client.pane(&pane)["terminalHarness"]["id"] == "registry.claude-acp"
    });
    assert_eq!(client.pane(&pane)["mode"], "terminal");
}

#[test]
fn the_hook_command_a_harness_runs_without_a_pane_ends_quietly_and_leaves_a_log() {
    let rig = Rig::new();
    let output = soyeht_command(&rig, None, &["__session-hook", "registry.codex-acp"])
        .stdin(fs::File::open("/dev/null").unwrap())
        .output()
        .unwrap();
    assert!(output.status.success());
    // The line is in the log file as well as on standard error: a harness shows its person none.
    let logged = fs::read_to_string(rig.path.join("logs/cli.log")).unwrap();
    assert!(logged.contains("cli.session_hook_ended"), "{logged}");
    assert!(logged.contains("no_binding"), "{logged}");
}

#[test]
fn a_hook_the_engine_refuses_leaves_a_line_in_both_logs_and_ends_quietly() {
    use super::terminal_sender::{create_terminal, pane_binding};
    let rig = Rig::new();
    let mut client = rig.client();
    let workspace = create_workspace(&mut client, "Refused", &rig.path, "refused-workspace");
    let pane = create_terminal(&mut client, &workspace, "refused-pane");
    let binding = pane_binding(&rig, &mut client, &pane, "refused-binding.txt");
    // A harness the registry has no entry for: the engine refuses what it is told.
    let input = rig.path.join("refused-payload.json");
    fs::write(&input, json!({"session_id":SESSION}).to_string()).unwrap();
    let said = soyeht_command(
        &rig,
        Some(&binding),
        &["__session-hook", "registry.nothing"],
    )
    .stdin(fs::File::open(&input).unwrap())
    .output()
    .unwrap();
    assert!(said.status.success(), "{}", stderr(&said));
    assert_eq!(said.stdout, b"{}\n");
    let cli = fs::read_to_string(rig.path.join("logs/cli.log")).unwrap();
    assert!(cli.contains("cli.session_hook_ended"), "{cli}");
    assert!(cli.contains("\"kind\":\"refused\""), "{cli}");
    assert!(cli.contains("\"error_kind\""), "{cli}");
    wait_until("the engine did not log the refused bind", || {
        fs::read_to_string(rig.path.join("engine.log"))
            .is_ok_and(|log| log.contains("engine.view_bind_refused"))
    });
}
