//! Enforces ADR 0079: the engine never runs an external command except
//! through `soyeht_process::run`, which has a deadline and refuses to start
//! on a thread that holds the Core lock.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::{
    fs,
    path::{Path, PathBuf},
};

#[path = "blocking_io_rule/git_probe.rs"]
mod git_probe;
#[path = "blocking_io_rule/segments.rs"]
mod segments;

/// Crates whose code runs inside the engine process.
const ENGINE_CRATES: &[&str] = &[
    "soyeht-engine",
    "soyeht-vcs",
    "soyeht-web",
    "soyeht-editor",
    "soyeht-usage",
    "soyeht-writing",
    "soyeht-store",
    "soyeht-lsp",
    "soyeht-skills",
    "soyeht-ink",
];

/// Files allowed to run a child process directly, and why that is safe.
const DIRECT_PROCESS_FILES: &[(&str, &str)] = &[
    (
        "soyeht-engine/src/agents/environment/probe.rs",
        "probes the login shell once in Core::open, before the Core is shared",
    ),
    (
        "soyeht-engine/src/usage/process.rs",
        "the Codex JSON-RPC conversation writes and reads one long-lived child; curl and \
         security go through soyeht_process::run_with_input. It runs only from \
         PreparedRefresh::read, off the lock, with its own deadline",
    ),
    (
        "soyeht-engine/src/usage/terminal.rs",
        "a usage source driven through a hidden pseudoterminal; it runs only from \
         PreparedRefresh::read, off the lock, with a deadline and a stopped process group",
    ),
];

fn engine_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

fn rust_files(directory: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, found);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            found.push(path);
        }
    }
}

/// A `#[cfg(...)]` line that holds for tests: `#[cfg(test)]` or `#[cfg(all(test, unix))]`, not
/// `cfg(not(test))` and not a feature such as `"test-hooks"`.
fn is_test_cfg(line: &str) -> bool {
    let Some(condition) = line.strip_prefix("#[cfg(") else {
        return false;
    };
    let unquoted = condition.split('"').step_by(2).collect::<String>();
    let words = unquoted
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .collect::<Vec<_>>();
    words.contains(&"test") && !words.contains(&"not")
}

/// The source before its first inline `#[cfg(test)]` module. A `#[cfg(test)] mod tests;` that
/// names a file of its own is no cut: the code after it ships, and the scan reads the module's
/// file on its own.
fn shipped(source: &str) -> &str {
    let lines = source.lines().collect::<Vec<_>>();
    let mut offset = 0;
    for (index, line) in lines.iter().enumerate() {
        if is_test_cfg(line)
            && lines
                .get(index + 1)
                .is_some_and(|next| next.contains("mod ") && !next.trim_end().ends_with(';'))
        {
            return &source[..offset];
        }
        offset += line.len() + 1;
    }
    source
}

#[test]
fn a_test_module_in_a_file_of_its_own_does_not_hide_the_code_after_it() {
    let source = "#[cfg(test)]\nmod tests;\n\nfn ships() { supervisor.call(request); }\n";
    assert_eq!(shipped(source), source);
    let inline = "fn ships() {}\n#[cfg(test)]\nmod tests {\n    fn hidden() {}\n}\n";
    assert_eq!(shipped(inline), "fn ships() {}\n");
}

/// The files and folders `files` declare as test modules with `#[cfg(test)] mod name;`: the
/// module's file and everything under its folder. A file is test code, not shipped, when it is
/// one of them or under one.
fn test_modules(files: &[PathBuf]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for file in files {
        let source = fs::read_to_string(file).unwrap();
        let name = file.file_stem().unwrap().to_string_lossy();
        let parent = file.parent().unwrap();
        let folder = if ["mod", "lib", "main"].contains(&name.as_ref()) {
            parent.to_path_buf()
        } else {
            parent.join(name.as_ref())
        };
        let lines = source.lines().collect::<Vec<_>>();
        for pair in lines.windows(2) {
            let declared = pair[1]
                .trim_end()
                .strip_suffix(';')
                .and_then(|declaration| declaration.rsplit_once("mod ").map(|(_, module)| module));
            if let (true, Some(module)) = (is_test_cfg(pair[0]), declared) {
                found.push(folder.join(format!("{module}.rs")));
                found.push(folder.join(module));
            }
        }
    }
    found
}

fn is_test_module(file: &Path, test_modules: &[PathBuf]) -> bool {
    test_modules
        .iter()
        .any(|module| file == module || file.starts_with(module))
}

#[test]
fn a_file_its_parent_declares_as_a_test_module_is_test_code() {
    let directory = std::env::temp_dir().join(format!("blocking-io-rule-{}", std::process::id()));
    fs::create_dir_all(directory.join("worktree")).unwrap();
    let parent = directory.join("worktree.rs");
    fs::write(
        &parent,
        "#[cfg(all(test, unix))]\nmod hardening_tests;\n#[cfg(feature = \"test-hooks\")]\nmod hooks;\n",
    )
    .unwrap();
    let modules = test_modules(&[parent]);
    let child = |name: &str| directory.join("worktree").join(name);
    assert!(is_test_module(&child("hardening_tests.rs"), &modules));
    assert!(is_test_module(&child("hardening_tests/inner.rs"), &modules));
    assert!(!is_test_module(&child("hooks.rs"), &modules));
    assert!(!is_test_module(&directory.join("worktree.rs"), &modules));
    assert!(!is_test_cfg("#[cfg(not(test))]"));
    fs::remove_dir_all(&directory).unwrap();
}

/// A std `Command` run without the bounded runner.
fn runs_process_directly(source: &str) -> bool {
    source.contains("Stdio::")
        || source.lines().any(|line| {
            let line = line.trim_start();
            line.starts_with(".output()")
                || line.starts_with(".status()")
                || line.starts_with(".spawn()")
                || line.contains("Command::new(") && line.contains(").output()")
        })
}

#[test]
fn every_engine_command_runs_through_the_bounded_runner() {
    let mut violations = Vec::new();
    let mut allowed_seen = Vec::new();
    for (relative, shipped) in shipped_sources() {
        if DIRECT_PROCESS_FILES
            .iter()
            .any(|(allowed, _)| *allowed == relative)
        {
            allowed_seen.push(relative);
            continue;
        }
        if runs_process_directly(&shipped) {
            violations.push(format!("{relative}: runs a process directly"));
        }
        // `run_git_with` is `run` behind the check that git can start without a system prompt
        // (ADR 0093).
        let bounded = ["soyeht_process::run(", "soyeht_process::run_git_with("];
        if shipped.contains("Command::new(") && !bounded.iter().any(|call| shipped.contains(call)) {
            violations.push(format!(
                "{relative}: builds a Command but never runs it through soyeht_process::run"
            ));
        }
    }
    assert!(
        violations.is_empty(),
        "external commands must use soyeht_process::run off the Core lock (ADR 0079):\n{}",
        violations.join("\n")
    );
    allowed_seen.sort();
    let mut allowed = DIRECT_PROCESS_FILES
        .iter()
        .map(|(file, _)| (*file).to_owned())
        .collect::<Vec<_>>();
    allowed.sort();
    assert_eq!(
        allowed_seen, allowed,
        "an allowlisted file moved or was removed"
    );
}

#[test]
fn the_rule_recognises_a_direct_process_run() {
    assert!(runs_process_directly(
        "let output = Command::new(\"git\").output();"
    ));
    assert!(runs_process_directly(
        "Command::new(\"git\")\n        .arg(\"status\")\n        .output()\n"
    ));
    assert!(runs_process_directly(".stdout(Stdio::piped())"));
    assert!(!runs_process_directly(
        "\"terminal/output\" => terminal.output(),"
    ));
    assert_eq!(
        shipped("fn a() {}\n#[cfg(test)]\nmod tests {\n    Stdio::piped();\n}\n"),
        "fn a() {}\n"
    );
}

/// Where the engine waits for the supervisor (`Supervisor::call`, `call_each`, `send_input`), by
/// file, and what runs it. Every one is the work of a job (`Core::spawn_background`,
/// `spawn_prompt_background`, `start_process`, `start_input`) or of an `Outcome::Offload`, never
/// code that holds the Core lock; the apply of each settles the answer under the lock. The table
/// may not grow: a new wait is a new job, and its file and count are added here with the reason
/// (ADR 0117, ADR 0126). A wait on the caller's thread under the lock fails here.
const SUPERVISOR_WAITS: &[(&str, usize, &str)] = &[
    (
        "soyeht-engine/src/agents/recovery.rs",
        2,
        "job: the requests a gap hides",
    ),
    (
        "soyeht-engine/src/agents/switching.rs",
        1,
        "jobs: the retired closes",
    ),
    (
        "soyeht-engine/src/agents/switching/candidate.rs",
        2,
        "work of the switch step jobs",
    ),
    (
        "soyeht-engine/src/agents/user_cli.rs",
        1,
        "the spawn of an adapter process: Launch::send (job or offload) and the switch candidate job",
    ),
    (
        "soyeht-engine/src/core.rs",
        2,
        "the connect job and Core::open, before the Core is shared",
    ),
    (
        "soyeht-engine/src/input.rs",
        5,
        "offloads: pane.input, and pane.view.say, whose paste, Enter and confirmations are written by two offloads that hold the pane's input turn",
    ),
    (
        "soyeht-engine/src/spawn_retry.rs",
        4,
        "jobs: closes, and the close of a workspace's processes together",
    ),
    (
        "soyeht-engine/src/supervisor_handle.rs",
        5,
        "the handle itself, start_input, the follow-up job",
    ),
    (
        "soyeht-engine/src/terminal_drain.rs",
        3,
        "jobs: the drain, the exit lookup and the ack",
    ),
    (
        "soyeht-engine/src/terminal_foreground.rs",
        1,
        "job and offload: the scan of what the terminals run",
    ),
    (
        "soyeht-engine/src/terminal_status/answer.rs",
        1,
        "job: the answer to a harness that asks whether its reports are read",
    ),
];

/// The waits in `shipped` source: `Supervisor::call`, `call_each` and `send_input`.
fn supervisor_waits(shipped: &str) -> usize {
    [".call", ".call_each", ".send_input", "pty_request"]
        .iter()
        .map(|name| calls_to(shipped, name))
        .sum()
}

/// The files that may name `call_supervisor`, the call that waits for the supervisor on a port
/// it is handed: the port's own module and the handle that wraps it.
const CALL_SUPERVISOR_FILES: &[&str] = &[
    "soyeht-engine/src/ports.rs",
    "soyeht-engine/src/supervisor_handle.rs",
];

/// The calls in `shipped` source to `name(`, outside comments and the definition of `name`.
fn calls_to(shipped: &str, name: &str) -> usize {
    let call = format!("{name}(");
    let definition = format!("fn {name}(");
    shipped
        .lines()
        .filter(|line| !line.trim_start().starts_with("//") && !line.contains(&definition))
        .map(|line| line.matches(&call).count())
        .sum()
}

/// The shipped source of each file of the engine crate, by its path with forward slashes.
fn shipped_engine_sources() -> Vec<(String, String)> {
    let root = engine_root();
    let mut files = Vec::new();
    rust_files(&root.join("soyeht-engine").join("src"), &mut files);
    let mut sources = Vec::new();
    for file in files {
        let relative = file
            .strip_prefix(&root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        // A file that is only test code (`tests.rs`, `test_panes.rs`, `save_temporary_tests.rs`)
        // is not shipped; a production file with "test" inside its name still is.
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        if name == "tests.rs"
            || name.starts_with("test_")
            || name.ends_with("_tests.rs")
            || relative.contains("/tests/")
        {
            continue;
        }
        let source = fs::read_to_string(&file).unwrap();
        sources.push((relative, shipped(&source).to_owned()));
    }
    sources.sort();
    sources
}

/// How many of the calls `count` finds each file has, where it has any.
fn calls_by_file(count: fn(&str) -> usize) -> Vec<(String, usize)> {
    shipped_engine_sources()
        .into_iter()
        .map(|(file, shipped)| (file, count(&shipped)))
        .filter(|(_, calls)| *calls > 0)
        .collect()
}

/// A table of allowed calls, as [`calls_by_file`] finds them.
fn allowed_calls(table: &[(&str, usize, &str)]) -> Vec<(String, usize)> {
    table
        .iter()
        .map(|(file, count, _)| ((*file).to_owned(), *count))
        .collect()
}

#[test]
fn requests_to_the_supervisor_under_the_core_lock_do_not_grow() {
    let stray = calls_by_file(|shipped| calls_to(shipped, "call_supervisor"))
        .into_iter()
        .map(|(file, _)| file)
        .filter(|file| !CALL_SUPERVISOR_FILES.contains(&file.as_str()))
        .collect::<Vec<_>>();
    assert!(
        stray.is_empty(),
        "call_supervisor waits for the supervisor on the caller's thread; use Supervisor::call \
         off the Core lock (ADR 0117):\n{}",
        stray.join("\n")
    );
    assert_eq!(
        calls_by_file(supervisor_waits),
        allowed_calls(SUPERVISOR_WAITS),
        "a request to the supervisor waits somewhere that is not a known job or offload (ADR 0117, \
         ADR 0126): wait through Supervisor::call off the lock, in an Outcome::Offload or a \
         Core::spawn_background job, settle the answer with Core::settle_supervisor, and add the \
         site to SUPERVISOR_WAITS with its reason"
    );
}

#[test]
fn the_supervisor_rule_recognises_a_waiting_call() {
    assert_eq!(
        calls_to("self.pty_request(Request::List)?;", "pty_request"),
        1
    );
    assert_eq!(
        calls_to("pub fn pty_request(&mut self) {}", "pty_request"),
        0
    );
    assert_eq!(calls_to("// self.pty_request(a)", "pty_request"), 0);
    assert_eq!(
        calls_to(
            "self.pty_request(a)?;\nself.pty_request(b)?;",
            "pty_request"
        ),
        2
    );
}

/// The checkpoint of the database flushes its file. Only the job of `store_checkpoint.rs` runs it.
#[test]
fn the_database_is_checkpointed_only_by_its_job() {
    let root = engine_root();
    let mut files = Vec::new();
    for name in ENGINE_CRATES {
        rust_files(&root.join(name).join("src"), &mut files);
    }
    let places = |call: &str| {
        let mut found = Vec::new();
        for file in &files {
            let source = fs::read_to_string(file).unwrap();
            if calls_to(shipped(&source), call) > 0 {
                let relative = file.strip_prefix(&root).unwrap().to_string_lossy();
                found.push(relative.replace('\\', "/"));
            }
        }
        found
    };
    assert_eq!(places("wal_checkpoint"), ["soyeht-store/src/checkpoint.rs"]);
    assert_eq!(
        places("store.checkpoint"),
        ["soyeht-engine/src/store_checkpoint.rs"]
    );
}

#[test]
fn the_supervisor_wait_rule_counts_every_way_to_wait() {
    assert_eq!(
        supervisor_waits("let r = supervisor.call(Request::List)?;\nlink.call_each(batch);"),
        2
    );
    assert_eq!(
        supervisor_waits("link.send_input(&turn, &carried, request)"),
        1
    );
    assert_eq!(supervisor_waits("self.pty_request(Request::List)?;"), 1);
    // Definitions and comments are not waits.
    assert_eq!(
        supervisor_waits("pub fn call(&self) {}\n// supervisor.call(a)\nfn send_input(&self) {}"),
        0
    );
}

// The usage readers touch no place macOS guards with a privacy question (ADR 0111): another
// app's container or group container, the user's media, or Safari's data. A reader that opened
// one would make macOS ask the person, on behalf of the engine, in the middle of a background
// refresh. The readers are `soyeht-usage` and the engine's `usage` module, which holds the macOS
// side (browser cookies, the keychain, the hidden command sessions). The third-party data they do
// read lives under `Library/Application Support` of apps that are not sandboxed, which the system
// does not guard that way: that list is `READ_UNDER_APPLICATION_SUPPORT`.

/// Names of places macOS asks the person about. A path that names one is a prompt.
const GUARDED: &[&str] = &[
    "Group Containers",
    "Library/Containers",
    "Library/Cookies",
    "Library/Safari",
    "Safari",
    "/Music",
    "Movies",
    "Pictures",
    "Photos",
    "Library/Mail",
    "Library/Messages",
    "Documents",
    "Desktop",
    "Downloads",
];

/// What the readers open under `Library/Application Support`: the profile folders of the
/// Chromium browsers and Firefox, whose cookies the browser source reads, and Cursor's state.
const READ_UNDER_APPLICATION_SUPPORT: &[&str] = &[
    "Google/Chrome",
    "Arc/User Data",
    "BraveSoftware/Brave-Browser",
    "Microsoft Edge",
    "Vivaldi",
    "Chromium",
    "Firefox/Profiles",
    "Cursor/User/globalStorage/state.vscdb",
];

/// The production lines of the readers: no comment, nothing from a test module or a fixture
/// host, which exists only with the `test-hooks` feature.
fn reader_lines() -> Vec<(String, usize, String)> {
    let mut files = Vec::new();
    rust_files(&engine_root().join("soyeht-usage/src"), &mut files);
    rust_files(&engine_root().join("soyeht-engine/src/usage"), &mut files);
    let mut lines = Vec::new();
    for file in files {
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        if name == "tests.rs" || name == "fixture_host.rs" {
            continue;
        }
        let text = fs::read_to_string(&file).unwrap();
        let production = shipped(&text);
        // The rules name a file with slashes, on every system.
        let shown = file
            .strip_prefix(engine_root())
            .unwrap()
            .display()
            .to_string()
            .replace('\\', "/");
        for (index, line) in production.lines().enumerate() {
            if !line.trim_start().starts_with("//") {
                lines.push((shown.clone(), index + 1, line.to_owned()));
            }
        }
    }
    lines
}

#[test]
fn the_usage_readers_name_no_place_macos_guards() {
    let mut found = Vec::new();
    for (file, number, line) in reader_lines() {
        for guarded in GUARDED {
            if line.contains(guarded) {
                found.push(format!("{file}:{number} names `{guarded}`"));
            }
        }
    }
    assert!(
        found.is_empty(),
        "a usage reader names a place macOS asks the person about: {found:#?}"
    );
}

#[test]
fn the_usage_readers_open_only_the_known_third_party_data() {
    // The files that name the root of another app's data, and nothing else may.
    let mut roots = std::collections::BTreeSet::new();
    for (file, _, line) in reader_lines() {
        if line.contains("Library/Application Support") {
            roots.insert(file);
        }
    }
    assert_eq!(
        roots.iter().map(String::as_str).collect::<Vec<_>>(),
        [
            "soyeht-engine/src/usage/browser.rs",
            "soyeht-usage/src/sources/cursor.rs"
        ],
        "a reader opens a folder of another app under Application Support"
    );
    // The list is kept true: a folder that no reader opens any more comes off it.
    let source = |path: &str| fs::read_to_string(engine_root().join(path)).unwrap();
    let text = source("soyeht-engine/src/usage/browser.rs")
        + &source("soyeht-usage/src/sources/cursor.rs");
    for name in READ_UNDER_APPLICATION_SUPPORT {
        assert!(
            text.contains(name),
            "{name} is listed but no reader opens it"
        );
    }
}

/// Where the code that runs inside the engine reads or removes a folder with all it holds
/// (`read_dir`, `remove_dir_all`, `WalkBuilder`), by file, and what runs it. Such work takes as long
/// as the folder is big, so it runs off the Core lock, except what ADR 0079 accepts under it ("What
/// still runs under the lock"). The table may not grow by a walk that holds the lock: a new one is
/// the work of an `Outcome::Offload` or of a `Core::spawn_background` job, and its file and count are
/// added here with that reason. A walk of a crate below the engine says so of its caller, whose calls
/// are counted in `CALLS_THAT_WALK`.
const FOLDER_WALKS: &[(&str, usize, &str)] = &[
    (
        "soyeht-engine/src/agents/adapter_install/place.rs",
        2,
        "job: the install of an adapter",
    ),
    (
        "soyeht-engine/src/avatars.rs",
        3,
        "job: the folder of a removed avatar; the sweep of Core::open, before the Core is shared",
    ),
    (
        "soyeht-engine/src/avatars/build.rs",
        2,
        "job: the build of an avatar's package",
    ),
    (
        "soyeht-engine/src/editor/project_files.rs",
        1,
        "offload: file.search; accepted under the lock with a replacement",
    ),
    (
        "soyeht-engine/src/editor/project_paths.rs",
        4,
        "offload: project.tree.list; job: project.entry.delete; accepted under the lock: one level \
         of a watched folder",
    ),
    (
        "soyeht-engine/src/experiment_export.rs",
        1,
        "accepted under the lock: pane.experiment.export",
    ),
    (
        "soyeht-engine/src/immutable_file.rs",
        1,
        "one level each: under the lock today for the folder of a document's image (ADR 0147, \
         step 5), and in the job of a message for the folder of its file",
    ),
    (
        "soyeht-engine/src/moves/arrival.rs",
        1,
        "job: the session folder of an arrival that was cancelled",
    ),
    (
        "soyeht-engine/src/moves/artifacts.rs",
        2,
        "jobs: the packing, the cleaning and the sweep of moves",
    ),
    (
        "soyeht-engine/src/moves/clone.rs",
        2,
        "jobs: the sweep and the removal of clones no move owns",
    ),
    (
        "soyeht-engine/src/moves/native/archive.rs",
        1,
        "offload and jobs: a harness's session of a move, unpacked and taken away",
    ),
    (
        "soyeht-engine/src/pane_observations/store.rs",
        1,
        "accepted under the lock: one level of an experiment capture's own folder",
    ),
    (
        "soyeht-engine/src/terminal_harness.rs",
        1,
        "Core::open, before the Core is shared",
    ),
    (
        "soyeht-engine/src/usage/browser.rs",
        1,
        "offload and schedule: the usage sources",
    ),
    (
        "soyeht-engine/src/usage/terminal.rs",
        1,
        "offload and schedule: the usage sources",
    ),
    (
        "soyeht-skills/src/store.rs",
        2,
        "Store::list and Store::delete: see CALLS_THAT_WALK",
    ),
    (
        "soyeht-store/src/backups.rs",
        1,
        "Backups::remove_old, one level: see CALLS_THAT_WALK",
    ),
    (
        "soyeht-store/src/segments/restore.rs",
        4,
        "one level of a pane's own output folder: empty for a pane being made under the lock, and read \
         in Core::open, before the Core is shared, for one that is restored; the removal of what was \
         set aside: see CALLS_THAT_WALK",
    ),
];

/// The calls of the engine to the functions of the crates below that walk, by file: the crate below
/// cannot say whether its caller holds the lock.
const CALLS_THAT_WALK: &[(&str, &str, usize, &str)] = &[
    (
        ".remove_old",
        "soyeht-engine/src/store_backups.rs",
        1,
        "job: the removal of the old backups of the database",
    ),
    (
        ".store.delete",
        "soyeht-engine/src/skills/deletion.rs",
        1,
        "offload: skills.delete",
    ),
    (
        ".store.list",
        "soyeht-engine/src/skills/mod.rs",
        1,
        "under the lock today, at most `skillEntries` manifests: skills.list and the listing after a \
         file event (ADR 0147, step 5)",
    ),
    (
        "::remove_set_aside",
        "soyeht-engine/src/pane_restore.rs",
        1,
        "job: the damaged files of a pane that closed",
    ),
];

/// The shipped source of every file of the crates that run inside the engine, by its path from the
/// engine's root, with forward slashes, in order.
fn shipped_sources() -> Vec<(String, String)> {
    shipped_sources_of(ENGINE_CRATES.iter().map(|krate| engine_root().join(krate)))
}

/// [`shipped_sources`] of the crates in `folders`.
fn shipped_sources_of(folders: impl Iterator<Item = PathBuf>) -> Vec<(String, String)> {
    let root = engine_root();
    let mut sources = Vec::new();
    for folder in folders {
        let mut files = Vec::new();
        rust_files(&folder.join("src"), &mut files);
        let test_modules = test_modules(&files);
        files.retain(|file| !is_test_module(file, &test_modules));
        sources.extend(files.iter().map(|file| {
            let relative = file.strip_prefix(&root).unwrap().to_string_lossy();
            let source = fs::read_to_string(file).unwrap();
            (relative.replace('\\', "/"), shipped(&source).to_owned())
        }));
    }
    sources.sort();
    sources
}

fn folder_walks(shipped: &str) -> usize {
    ["read_dir", "remove_dir_all", "WalkBuilder::new"]
        .iter()
        .map(|name| calls_to(shipped, name))
        .sum()
}

#[test]
fn a_folder_is_walked_only_where_the_core_lock_is_known_not_to_be_held() {
    let sources = shipped_sources();
    let walks = sources
        .iter()
        .map(|(file, source)| (file.as_str(), folder_walks(source)))
        .filter(|(_, count)| *count > 0)
        .collect::<Vec<_>>();
    let known = FOLDER_WALKS
        .iter()
        .map(|(file, count, _)| (*file, *count))
        .collect::<Vec<_>>();
    assert_eq!(
        walks, known,
        "a folder is walked somewhere that is not known to run off the Core lock (ADR 0079): walk it \
         in an Outcome::Offload or a Core::spawn_background job, and add the site to FOLDER_WALKS \
         with its reason; one in a crate below the engine also adds the calls that reach it to \
         CALLS_THAT_WALK"
    );
    let calls = CALLS_THAT_WALK
        .iter()
        .map(|(call, ..)| *call)
        .flat_map(|call| {
            sources
                .iter()
                .map(move |(file, source)| (call, file.as_str(), calls_to(source, call)))
        })
        .filter(|(_, _, count)| *count > 0)
        .collect::<Vec<_>>();
    let known = CALLS_THAT_WALK
        .iter()
        .map(|(call, file, count, _)| (*call, *file, *count))
        .collect::<Vec<_>>();
    assert_eq!(
        calls, known,
        "a call that walks a folder in another crate is not known to run off the Core lock"
    );
}

#[test]
fn the_folder_rule_recognises_a_walk() {
    assert_eq!(folder_walks("for entry in std::fs::read_dir(&root)? {"), 1);
    assert_eq!(folder_walks("fs::remove_dir_all(path)?;"), 1);
    assert_eq!(folder_walks("ignore::WalkBuilder::new(&root)"), 1);
    assert_eq!(
        folder_walks("// fs::read_dir(root)\nfs::remove_file(path)?;"),
        0
    );
}

/// Where a text is parsed for its colors: what makes the tree, the calls to it, and what refuses a
/// thread that holds the Core lock and is the only one that may call it. A parse takes as long as
/// the text is large, and seconds when the text is not what its language says.
const PARSES: &[(&str, &str, usize)] = &[
    (".parse_with_options", "soyeht-editor/src/syntax.rs", 1),
    (
        ".parse_while",
        "soyeht-engine/src/editor/syntax_trees.rs",
        1,
    ),
];

#[test]
fn a_text_is_parsed_only_where_a_thread_with_the_core_lock_is_refused() {
    let sources = shipped_sources();
    let found = PARSES
        .iter()
        .flat_map(|(call, ..)| {
            sources
                .iter()
                .map(move |(file, source)| (*call, file.as_str(), calls_to(source, call)))
        })
        .filter(|(_, _, count)| *count > 0)
        .collect::<Vec<_>>();
    assert_eq!(
        found, PARSES,
        "a parse outside `parse_off_the_lock`, which refuses a thread that holds the Core lock"
    );
    let (_, trees) = sources
        .iter()
        .find(|(file, _)| file == "soyeht-engine/src/editor/syntax_trees.rs")
        .unwrap();
    let guarded = trees.split("fn parse_off_the_lock(").nth(1).unwrap();
    let guarded = guarded.split("\n}\n").next().unwrap();
    assert_eq!(calls_to(guarded, "refuse_under_lock"), 1);
    assert_eq!(calls_to(guarded, ".parse_while"), 1);
}
