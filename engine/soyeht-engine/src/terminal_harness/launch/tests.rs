use super::*;

fn folder() -> crate::test_paths::Folder {
    crate::test_paths::scratch_folder("launch")
}

/// A program of the Gemini CLI package of `release`, installed as npm lays it out.
fn gemini_program(directory: &Path, release: &str) -> PathBuf {
    let package = directory.join("lib/node_modules/@google/gemini-cli");
    std::fs::create_dir_all(package.join("bundle")).unwrap();
    let manifest = json!({"name":GEMINI_PACKAGE,"version":release});
    std::fs::write(package.join("package.json"), manifest.to_string()).unwrap();
    // A manifest nearer the program that is not the package's is walked over.
    std::fs::write(package.join("bundle/package.json"), r#"{"type":"module"}"#).unwrap();
    package.join("bundle/gemini.js")
}

fn started(harness: &str, directory: &Path) -> Start {
    started_as(harness, directory, &gemini_program(directory, "0.46.0"))
}

fn started_as(harness: &str, directory: &Path, program: &Path) -> Start {
    start(
        directory,
        harness,
        program,
        "instance-1",
        &Binding::generate().unwrap(),
        &tools(directory.join("no-managed-servers")),
    )
    .unwrap()
}

#[test]
fn a_thread_holding_the_core_lock_cannot_prepare_a_launch() {
    let directory = folder();
    let program = gemini_program(&directory, "0.46.0");
    let _held = soyeht_process::forbid("Core");
    let refused = start(
        &directory,
        GEMINI,
        &program,
        "instance-1",
        &Binding::generate().unwrap(),
        &tools(directory.join("no-managed-servers")),
    );
    let refused = refused.err().unwrap().to_string();
    assert!(refused.contains("Core lock is held"), "{refused}");
}

/// A machine with the Soyeht server installed, and `managed` as the administrator's file.
pub(in crate::terminal_harness) fn tools(managed: PathBuf) -> Tools {
    let args = ["--data-dir".to_owned(), "/data".to_owned()];
    Tools {
        server: Some(("/opt/soyeht/soyeht-mcp".into(), args)),
        claude_managed: managed,
    }
}

/// The arguments of Codex that give it the Soyeht server: three keys, each after a `-c`.
const CODEX_SERVER_WORDS: usize = 6;

#[test]
fn a_harness_whose_server_can_know_its_pane_is_given_the_soyeht_server_and_no_other_is() {
    let directory = folder();
    for (harness, given) in [
        (CLAUDE_HARNESS_ID, true),
        (CODEX, true),
        // Its servers belong to a background service, which may be another pane's.
        (OPENCODE, false),
        // No per-launch entry of these was seen to work.
        (CURSOR, false),
        (GEMINI, false),
        (ANTIGRAVITY, false),
    ] {
        let start = started(harness, &directory);
        let told = start.args.join(" ");
        assert_eq!(told.contains(SERVER_NAME), given, "{harness}");
        assert_eq!(told.contains("soyeht-mcp"), given, "{harness}");
        // The binding is in the environment of the process, never in what `ps` shows.
        assert!(!start.env.contains_key(PANE_BINDING_ENV), "{harness}");
    }
}

#[test]
fn a_codex_that_cannot_be_told_its_session_still_gets_the_server_and_no_hook() {
    let directory = folder();
    let tools = tools(directory.join("no-managed-servers"));
    let start = codex(&directory, Path::new("/bin/codex"), false, &tools).unwrap();
    assert_eq!(start.args.len(), CODEX_SERVER_WORDS);
    assert!(start.args.join(" ").contains(SERVER_NAME));
}

#[test]
fn only_a_codex_that_is_a_script_goes_without_a_server_whose_folder_a_script_cannot_be_given() {
    let directory = folder();
    let mut tools = tools(directory.join("no-managed-servers"));
    tools.server.as_mut().unwrap().1[1] = "C:\\Users\\O'Brien\\100%".into();
    for (program, given) in [("codex.exe", true), ("codex.cmd", false)] {
        let start = codex(&directory, Path::new(program), false, &tools).unwrap();
        assert_eq!(start.args.join(" ").contains(SERVER_NAME), given);
    }
}

#[test]
fn a_claude_that_cannot_have_the_server_starts_without_it_and_is_not_told_of_it() {
    let directory = folder();
    let managed = directory.join("managed-mcp.json");
    std::fs::write(&managed, "{}").unwrap();
    let mut missing = tools(directory.join("no-managed-servers"));
    missing.server = None;
    for tools in [&tools(managed), &missing] {
        let program = directory.join("bin/claude");
        let start = claude(
            &directory,
            &program,
            "instance-1",
            &Binding::generate().unwrap(),
            tools,
        )
        .unwrap();
        assert_eq!(start.args[0], "--settings");
        assert_eq!(start.args[2], "--session-id");
        assert_eq!(start.args.len(), 4);
        let settings: Value = serde_json::from_str(&start.args[1]).unwrap();
        assert!(settings.get("autoMode").is_none() && settings["hooks"].is_object());
    }
    let codex = codex(&directory, Path::new("/bin/codex"), true, &missing).unwrap();
    assert!(!codex.args.join(" ").contains(SERVER_NAME));
    assert!(claude_managed_servers().ends_with("managed-mcp.json"));
}

#[test]
fn a_missing_server_is_left_out_and_logged_once() {
    // The unit tests run where no `soyeht-mcp` is installed.
    for harness in [CLAUDE_HARNESS_ID, OPENCODE] {
        assert!(Tools::of(&folder(), harness, None).server.is_none());
    }
    let streak = Mutex::new(Streak::once());
    assert!(report_without_server(&streak, "program:internal"));
    assert!(!report_without_server(&streak, "program:internal"));
}

#[test]
fn the_server_entry_keeps_a_spaced_folder_name_whole_on_every_system() {
    for (command, data) in [
        ("/opt/So yeht/soyeht-mcp", "/home/a person/data"),
        (
            r"C:\Program Files\Soyeht\soyeht-mcp.exe",
            r"C:\Users\A Person\AppData\Local\soyeht",
        ),
    ] {
        let args = ["--data-dir".to_owned(), data.to_owned()];
        let servers = claude_servers(command, &args);
        assert_eq!(
            servers,
            json!({"mcpServers":{"soyeht-workspace":
                {"type":"stdio","command":command,"args":["--data-dir",data]}}})
        );
        // The rule of a Windows script refuses none of these.
        let codex = codex_server(command, &args, true).unwrap();
        assert_eq!(
            codex,
            [
                "-c",
                &format!("mcp_servers.soyeht-workspace.command='{command}'"),
                "-c",
                &format!("mcp_servers.soyeht-workspace.args=['--data-dir','{data}']"),
                "-c",
                "mcp_servers.soyeht-workspace.env_vars=['SOYEHT_PANE_BINDING']",
            ]
        );
        assert_eq!(codex.len(), CODEX_SERVER_WORDS);
    }
}

#[test]
fn codex_on_windows_starts_without_the_server_when_a_script_could_not_be_given_its_folder() {
    let command = r"C:\Program Files\Soyeht\soyeht-mcp.exe";
    for data in [r"C:\Users\O'Brien\soyeht", r"C:\Users\100%\soyeht"] {
        let args = ["--data-dir".to_owned(), data.to_owned()];
        assert_eq!(codex_server(command, &args, true), None, "{data}");
        let elsewhere = codex_server(command, &args, false).unwrap();
        assert_eq!(elsewhere.len(), CODEX_SERVER_WORDS, "{data}");
    }
}

#[test]
fn claude_is_given_the_hook_and_the_session_id_it_names_its_record_by() {
    let directory = folder();
    let start = started(CLAUDE_HARNESS_ID, &directory);
    // `--mcp-config` takes every word up to the next option, so another one follows it.
    assert_eq!(start.args[0], "--mcp-config");
    assert_eq!(start.args[2], "--settings");
    assert_eq!(start.args[4], "--session-id");
    assert_eq!(start.args[5], start.session_id);
    assert_eq!(start.args.len(), 6);
    let settings: Value = serde_json::from_str(&start.args[3]).unwrap();
    // Its auto mode is told what the server is, and no permission is granted.
    let told = &settings["autoMode"]["environment"];
    assert_eq!(told[0], "$defaults");
    assert!(told[1].as_str().unwrap().contains(SERVER_NAME));
    assert!(settings.get("permissions").is_none());
    assert_eq!(
        settings["hooks"]["SessionStart"][0]["hooks"][0]["args"][3],
        CLAUDE_HARNESS_ID
    );
    // The events of its question dialog tell the same command, beside the experiment's hook.
    for event in [
        "PermissionRequest",
        "PostToolUse",
        "Stop",
        "UserPromptSubmit",
    ] {
        let hooks = settings["hooks"][event][0]["hooks"].as_array().unwrap();
        assert_eq!(hooks.len(), 2, "{event}");
        assert_eq!(hooks[0]["args"][2], "__experiment-hook");
        assert_eq!(hooks[1]["args"][2], "__session-hook");
    }
    assert!(start.env.is_empty() && start.log.is_empty());
}

#[cfg(unix)]
#[test]
fn the_hook_of_a_failed_turn_is_written_only_for_a_release_known_to_have_it() {
    let directory = folder();
    let package = directory.join("lib/node_modules/@anthropic-ai/claude-code");
    std::fs::create_dir_all(&package).unwrap();
    for (release, written) in [
        (Some("2.1.77"), false),
        (Some("2.1.78"), true),
        (Some("2.1.354"), true),
        (Some("soon"), false),
        // Installed another way: nothing says its release.
        (None, false),
    ] {
        let program = match release {
            Some(release) => {
                let manifest = json!({"name":CLAUDE_PACKAGE,"version":release});
                std::fs::write(package.join("package.json"), manifest.to_string()).unwrap();
                package.join("cli.js")
            }
            None => directory.join("bin/claude"),
        };
        let start = started_as(CLAUDE_HARNESS_ID, &directory, &program);
        let at = start
            .args
            .iter()
            .position(|arg| arg == "--settings")
            .unwrap();
        let settings: Value = serde_json::from_str(&start.args[at + 1]).unwrap();
        assert_eq!(
            settings["hooks"]["StopFailure"].is_array(),
            written,
            "{release:?}"
        );
        assert!(settings["hooks"]["Stop"].is_array());
    }
}

// Windows gets no hook on its command line (`LINE_HOOKS`).
#[cfg(unix)]
#[test]
fn codex_gets_an_override_of_its_configuration_for_each_event_and_no_file() {
    let directory = folder();
    let start = started(CODEX, &directory);
    let hooks = &start.args[CODEX_SERVER_WORDS..];
    assert_eq!(hooks.len(), 2 * CODEX_HOOK_EVENTS.len());
    for (pair, event) in hooks.chunks(2).zip(CODEX_HOOK_EVENTS) {
        assert_eq!(pair[0], "-c");
        assert!(
            pair[1].starts_with(&format!(
                "hooks.{event}=[{{hooks=[{{type=\"command\",command=\""
            )),
            "{}",
            pair[1]
        );
        assert!(pair[1].contains("__session-hook"));
    }
    assert!(start.session_id.is_empty());
    assert!(!directory.join(HOOK_FILES).exists());
}

#[test]
fn codex_is_started_without_its_shared_server_when_its_release_can_be() {
    let directory = folder();
    let last = |release: &str| {
        let program = format!("/opt/homebrew/Caskroom/codex/{release}/codex");
        started_as(CODEX, &directory, Path::new(&program))
            .args
            .pop()
    };
    assert_eq!(last("0.179.0").as_deref(), Some("--no-daemon"));
    assert_ne!(last("0.155.0").as_deref(), Some("--no-daemon"));
}

#[test]
fn a_machine_that_has_gemini_defaults_leaves_the_pane_untold() {
    let folder = folder();
    let defaults = folder.join("system-defaults.json");
    assert!(!defaults_taken(&defaults));
    std::fs::write(&defaults, "{}").unwrap();
    assert!(defaults_taken(&defaults));
    // The place is the program's own, never one an environment of the engine moves.
    assert!(default_defaults_file().ends_with("system-defaults.json"));
}

#[cfg(unix)]
#[test]
fn gemini_gets_a_defaults_file_by_the_environment_and_writes_it_once() {
    let directory = folder();
    let start = started(GEMINI, &directory);
    if gemini_defaults_taken() {
        // This machine has Gemini defaults of its own, which are not replaced.
        assert!(start.env.is_empty());
        return;
    }
    assert!(start.args.is_empty());
    let path = &start.env[GEMINI_SYSTEM_DEFAULTS_ENV];
    assert_eq!(
        Path::new(path),
        directory
            .join(HOOK_FILES)
            .join("gemini-system-defaults.json")
    );
    let written = std::fs::metadata(path).unwrap().modified().unwrap();
    let settings: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    assert_eq!(
        settings["hooks"].as_object().unwrap().len(),
        GEMINI_HOOK_EVENTS.len()
    );
    for event in GEMINI_HOOK_EVENTS {
        let hook = &settings["hooks"][event][0]["hooks"][0];
        assert_eq!(hook["type"], "command", "{event}");
        assert!(
            hook["command"]
                .as_str()
                .unwrap()
                .ends_with(" 'registry.gemini'"),
            "{event}"
        );
    }
    // A second pane's launch finds the file as it is.
    started(GEMINI, &directory);
    assert_eq!(
        std::fs::metadata(path).unwrap().modified().unwrap(),
        written
    );
}

#[test]
fn a_gemini_that_wants_root_owned_defaults_is_given_the_session_id_and_no_file() {
    let directory = folder();
    for release in [
        "0.60.0",
        "0.74.1",
        "0.76.0-nightly.20261218.gd2cc59adf",
        "1.0.0",
    ] {
        let start = started_as(GEMINI, &directory, &gemini_program(&directory, release));
        assert_eq!(
            start.args,
            ["--session-id", start.session_id.as_str()],
            "{release}"
        );
        assert!(soyeht_transcript::is_session_id(&start.session_id));
        assert!(start.env.is_empty() && start.log.is_empty(), "{release}");
    }
    assert!(!directory.join(HOOK_FILES).exists());
}

#[cfg(unix)]
#[test]
fn a_gemini_before_the_root_rule_keeps_its_hook_and_is_given_no_id() {
    let directory = folder();
    for release in ["0.46.0", "0.59.0"] {
        let start = started_as(GEMINI, &directory, &gemini_program(&directory, release));
        assert!(
            start.args.is_empty() && start.session_id.is_empty(),
            "{release}"
        );
        assert_eq!(
            start.env.contains_key(GEMINI_SYSTEM_DEFAULTS_ENV),
            !gemini_defaults_taken(),
            "{release}"
        );
    }
}

#[test]
fn a_gemini_whose_release_cannot_be_told_is_given_nothing() {
    let directory = folder();
    let program = gemini_program(&directory, "soon");
    let manifest = program.parent().unwrap().with_file_name("package.json");
    for (program, written) in [
        (&directory.join("bin/gemini"), None),
        (&program, None),
        (&program, Some(r#"{"name":"another","version":"0.46.0"}"#)),
        (&program, Some("not json")),
    ] {
        if let Some(written) = written {
            std::fs::write(&manifest, written).unwrap();
        }
        let start = started_as(GEMINI, &directory, program);
        assert!(start.args.is_empty() && start.env.is_empty(), "{written:?}");
        assert!(start.session_id.is_empty());
    }
    assert!(!directory.join(HOOK_FILES).exists());
}

#[cfg(unix)]
#[test]
fn cursor_gets_a_plugin_folder_whose_hook_runs_at_the_start_of_a_chat() {
    let directory = folder();
    let start = started(CURSOR, &directory);
    assert_eq!(start.args[0], "--plugin-dir");
    let plugin = Path::new(&start.args[1]);
    assert!(plugin.join(".cursor-plugin/plugin.json").is_file());
    let hooks: Value =
        serde_json::from_slice(&std::fs::read(plugin.join("hooks/hooks.json")).unwrap()).unwrap();
    assert_eq!(hooks["version"], 1);
    assert!(
        hooks["hooks"]["sessionStart"][0]["command"]
            .as_str()
            .unwrap()
            .contains("__session-hook")
    );
}

#[test]
fn opencode_is_given_an_id_it_accepts_and_the_engine_can_name_a_record_by() {
    let directory = folder();
    let first = started(OPENCODE, &directory);
    assert_eq!(first.args, ["--session", first.session_id.as_str()]);
    assert!(first.session_id.starts_with("ses_") && first.session_id.len() == 30);
    assert!(soyeht_transcript::is_session_id(&first.session_id));
    assert_ne!(first.session_id, started(OPENCODE, &directory).session_id);
}

#[test]
fn antigravity_is_given_a_log_of_its_own_in_a_private_folder() {
    let directory = folder();
    let start = started(ANTIGRAVITY, &directory);
    assert_eq!(start.args, ["--log-file", start.log.as_str()]);
    assert_eq!(
        Path::new(&start.log),
        directory.join(LOG_FILES).join("instance-1.log")
    );
    assert!(directory.join(LOG_FILES).is_dir());
}

#[test]
fn a_harness_with_no_way_to_be_told_is_not_started() {
    let error = start(
        Path::new("/unused"),
        "registry.other",
        Path::new("/unused/other"),
        "i",
        &Binding::generate().unwrap(),
        &tools("/unused".into()),
    )
    .err()
    .unwrap();
    assert!(matches!(error, crate::errors::Error::HarnessUnavailable(_)));
    // Its program is not even looked for.
    assert!(!starts_bound("registry.other", || unreachable!()));
    assert!(starts_bound(OPENCODE, || Some("/unused".into())));
    assert!(!starts_bound(OPENCODE, || None));
}

#[test]
fn a_pane_starts_bound_only_where_its_harness_can_be_told() {
    let bound = |line_hooks, gemini| {
        WAYS.iter()
            .filter(|(_, way)| told(*way, line_hooks, || gemini))
            .map(|(id, _)| *id)
            .collect::<Vec<_>>()
    };
    assert_eq!(bound(true, GeminiWay::Hook), WAYS.map(|(id, _)| id));
    assert_eq!(
        bound(true, GeminiWay::Untold),
        [CLAUDE_HARNESS_ID, CODEX, CURSOR, OPENCODE, ANTIGRAVITY]
    );
    // Windows: the hooks of one command line are not given, and an id needs none.
    assert_eq!(
        bound(false, GeminiWay::Id),
        [CLAUDE_HARNESS_ID, GEMINI, OPENCODE, ANTIGRAVITY]
    );
}

#[test]
fn the_release_of_gemini_says_how_it_is_told_its_session() {
    let old = Some(Version::new(0, 46, 0));
    let root_owned = Some(GEMINI_ROOT_OWNED_DEFAULTS);
    assert_eq!(gemini_way(root_owned, false, || true), GeminiWay::Id);
    assert_eq!(gemini_way(old, true, || false), GeminiWay::Hook);
    // The machine has defaults of its own, which are not replaced.
    assert_eq!(gemini_way(old, true, || true), GeminiWay::Untold);
    assert_eq!(gemini_way(old, false, || false), GeminiWay::Untold);
    assert_eq!(gemini_way(None, true, || false), GeminiWay::Untold);
}

#[test]
fn a_gemini_pane_starts_bound_by_the_release_of_the_program_it_is_given() {
    let directory = folder();
    let bound = |release| {
        let program = gemini_program(&directory, release);
        starts_bound(GEMINI, || Some(program))
    };
    assert!(bound("0.60.0"));
    assert!(!bound("soon"));
    #[cfg(unix)]
    assert_eq!(bound("0.46.0"), !gemini_defaults_taken());
}

/// The pane's header and `agent.list` name a harness only when the scan of the foreground
/// knows it: one that can be started and is not known there would run unnamed.
#[test]
fn every_harness_a_pane_can_start_is_known_by_the_foreground_scan() {
    for (harness, _) in WAYS {
        assert!(crate::terminal_foreground::knows(harness), "{harness}");
    }
}

#[test]
fn a_text_stays_one_toml_string_whatever_it_holds() {
    assert_eq!(toml_literal(r"C:\a b"), r"'C:\a b'");
    assert_eq!(toml_literal("it's"), "\"it's\"");
    assert_eq!(toml_literal("a\nb"), "\"a\\nb\"");
    assert_eq!(toml_string("a\\b\"c"), "\"a\\\\b\\\"c\"");
    // A control character would end a line of the configuration, or be refused by it.
    assert_eq!(
        toml_string("a\nb\tc\u{1b}d\u{7f}"),
        "\"a\\nb\\tc\\u001Bd\\u007F\""
    );
}

#[cfg(unix)]
#[test]
fn every_folder_of_the_hook_files_is_private() {
    use std::os::unix::fs::PermissionsExt;
    let directory = folder();
    started(CURSOR, &directory);
    for relative in [
        "harness-hooks",
        "harness-hooks/cursor-plugin",
        "harness-hooks/cursor-plugin/hooks",
    ] {
        let mode = std::fs::metadata(directory.join(relative))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o077, 0, "{relative}");
    }
}

#[test]
fn claude_script_passes_hook_files_without_quotes_and_separates_panes() {
    let directory = folder();
    let tools = tools(directory.join("no-managed-servers"));
    let first_binding = Binding::generate().unwrap();
    let second_binding = Binding::generate().unwrap();
    let first = claude(
        &directory,
        Path::new(r"C:\npm\claude.cmd"),
        "pane-a",
        &first_binding,
        &tools,
    )
    .unwrap();
    let second = claude(
        &directory,
        Path::new(r"C:\npm\CLAUDE.BAT"),
        "pane-b",
        &second_binding,
        &tools,
    )
    .unwrap();
    for launch in [&first, &second] {
        assert!(launch.args.iter().all(|arg| !arg.contains('"')));
    }
    assert_eq!(first.args[1], second.args[1]);
    assert_ne!(first.args[3], second.args[3]);
    let mcp: Value = serde_json::from_slice(&std::fs::read(&first.args[1]).unwrap()).unwrap();
    assert!(mcp["mcpServers"][SERVER_NAME]["command"].is_string());
    let first_settings: Value =
        serde_json::from_slice(&std::fs::read(&first.args[3]).unwrap()).unwrap();
    let second_settings: Value =
        serde_json::from_slice(&std::fs::read(&second.args[3]).unwrap()).unwrap();
    assert_eq!(
        first_settings["hooks"]["Stop"][0]["hooks"][0]["args"][3],
        first_binding.expose()
    );
    assert_eq!(
        second_settings["hooks"]["Stop"][0]["hooks"][0]["args"][3],
        second_binding.expose()
    );
    let own = Path::new(&first.args[3]);
    assert_eq!(settings_file(&first.args), Some(own));
    assert_eq!(own, directory.join(LOG_FILES).join("pane-a.json"));
    // The settings of a person's own are never taken for them.
    assert_eq!(
        settings_file(&["--settings".into(), "/home/me/settings.json".into()]),
        None
    );
}

#[test]
fn an_npm_shim_finds_its_release_in_its_sibling_node_modules_without_shadowing_parents() {
    let directory = folder();
    let npm = directory.join("npm");
    let write_pkg = |base: &Path, pkg: &str, ver: &str| {
        let dir = base.join("node_modules").join(pkg);
        std::fs::create_dir_all(&dir).unwrap();
        let body = json!({"name": pkg, "version": ver}).to_string();
        std::fs::write(dir.join("package.json"), body).unwrap();
    };
    write_pkg(&npm, GEMINI_PACKAGE, "0.60.0");
    write_pkg(&npm, CLAUDE_PACKAGE, "2.1.78");
    let gemini_cmd = npm.join("gemini.cmd");
    assert!(starts_bound(GEMINI, || Some(gemini_cmd.clone())));
    let start = started_as(GEMINI, &directory, &gemini_cmd);
    assert_eq!(start.args, ["--session-id", start.session_id.as_str()]);
    let claude_start = started_as(CLAUDE_HARNESS_ID, &directory, &npm.join("claude.cmd"));
    let bytes = std::fs::read(&claude_start.args[3]).unwrap();
    let settings: Value = serde_json::from_slice(&bytes).unwrap();
    assert!(settings["hooks"]["StopFailure"].is_array());
    // A parent manifest (Unix canonical layout) wins over a sibling node_modules.
    let canonical = gemini_program(&directory, "0.46.0");
    write_pkg(canonical.parent().unwrap(), GEMINI_PACKAGE, "0.99.0");
    let found = installed_release(&canonical, GEMINI_PACKAGE);
    assert_eq!(found, Some(Version::new(0, 46, 0)));
}

#[cfg(unix)]
#[test]
fn a_symlinked_program_entry_still_finds_its_installed_package_release() {
    let directory = folder();
    let target = gemini_program(&directory, "0.60.0");
    std::fs::write(&target, "#!/bin/sh\n").unwrap();
    let link = directory.join("bin/gemini");
    std::fs::create_dir_all(link.parent().unwrap()).unwrap();
    soyeht_platform::fs::symlink(&target, &link).unwrap();
    assert_eq!(
        installed_release(&link, GEMINI_PACKAGE),
        Some(Version::new(0, 60, 0))
    );
}

#[cfg(windows)]
#[test]
fn a_harness_whose_hook_is_a_command_line_starts_without_one_on_windows() {
    let directory = folder();
    for harness in [CODEX, GEMINI, CURSOR] {
        let start = started(harness, &directory);
        assert!(!start.args.iter().any(|arg| arg.contains("hook")));
        assert!(start.env.is_empty());
    }
}
