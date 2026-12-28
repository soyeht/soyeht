use super::sample as program;
use super::*;
use soyeht_protocol::ReadinessSystem;

const SYSTEMS: [ReadinessSystem; 4] = [
    ReadinessSystem::Macos,
    ReadinessSystem::Debian,
    ReadinessSystem::Fedora,
    ReadinessSystem::Windows,
];

/// A `PATH` of this person: the folders `which` would search.
fn on_path(folder: &str) -> bool {
    ["/users/x/.local/bin/", "/opt/homebrew/bin/", "/c/tools/"]
        .iter()
        .any(|path| folder.ends_with(path) || folder == *path)
}

fn named(programs: &[Program]) -> Option<&'static str> {
    pick(programs, &on_path).map(|matched| matched.known.name())
}

const CURSOR_NODE: &str = "/Users/x/.local/share/cursor-agent/versions/2026.09.02-c22c1a3/node";
const CURSOR_SCRIPT: &str =
    "/Users/x/.local/share/cursor-agent/versions/2026.09.02-c22c1a3/index.js";

/// The foreground programs of the four harnesses as `ps` showed them on the real binaries.
fn measured() -> Vec<(&'static str, &'static str, Program)> {
    vec![
        (
            "Claude",
            "2.1.325",
            program(
                10,
                None,
                "/Users/x/.local/share/claude/versions/2.1.325",
                &["claude", "--strict-mcp-config"],
            ),
        ),
        (
            "Codex",
            "0.169.0",
            program(
                11,
                None,
                "/opt/homebrew/Caskroom/codex/0.169.0/bin/codex",
                &["codex", "--disable", "hooks"],
            ),
        ),
        (
            "OpenCode",
            "2.2.5",
            program(
                12,
                None,
                "/opt/homebrew/Cellar/opencode-v2/2.2.5/bin/opencode",
                &["opencode", "--standalone"],
            ),
        ),
        (
            "Cursor",
            "2026.09.02-c22c1a3",
            program(
                13,
                None,
                CURSOR_NODE,
                &[
                    "/Users/x/.local/bin/cursor-agent",
                    "--use-system-ca",
                    CURSOR_SCRIPT,
                    "--approve-mcps",
                    "--trust",
                ],
            ),
        ),
    ]
}

#[test]
fn each_harness_is_known_by_the_shape_its_real_binary_has_and_its_version_by_the_path() {
    for (name, version, program) in measured() {
        let programs = [program];
        let matched = pick(&programs, &on_path).unwrap();
        assert_eq!(matched.known.name(), name);
        assert_eq!(matched.version().as_deref(), Some(version), "{name}");
    }
}

#[test]
fn the_registry_ids_are_the_registrys_own() {
    for harness in HARNESSES {
        assert!(KNOWN.iter().any(|known| known.id == harness.id));
    }
    for known in &KNOWN {
        assert!(naming::builtin_label(known.id).is_some(), "{}", known.id);
        // The label's first word ("Gemini" of "Gemini CLI"); the command can be shorter
        // than the product (`agy` is Antigravity).
        let product = known.name().split(' ').next().unwrap().to_lowercase();
        assert!(known.id.contains(&product), "{} / {product}", known.id);
    }
}

#[test]
fn gemini_is_known_by_its_install_layout_or_its_command() {
    let linked = program(
        1,
        None,
        "/opt/homebrew/bin/node",
        &["node", "/opt/homebrew/bin/gemini"],
    );
    assert_eq!(named(&[linked]), Some("Gemini CLI"));
    let packaged = program(
        1,
        None,
        "/usr/local/bin/node",
        &["node", "/x/node_modules/@google/gemini-cli/dist/index.js"],
    );
    assert_eq!(named(&[packaged]), Some("Gemini CLI"));
}

#[test]
fn an_npm_install_hint_names_the_package_the_table_knows_the_harness_by() {
    let mut checked = Vec::new();
    for harness in HARNESSES {
        let known = KNOWN.iter().find(|known| known.id == harness.id).unwrap();
        let packages = SYSTEMS
            .iter()
            .filter_map(|system| harness.hints.for_system(system))
            .filter_map(|hint| hint.strip_prefix("npm install -g "));
        for package in packages {
            let current = known
                .layouts
                .iter()
                .find_map(|layout| layout.strip_prefix("node_modules/"));
            assert_eq!(current, Some(package), "{}", known.name());
            checked.push(known.name());
        }
    }
    // The hints that are npm commands today: a reworded one must not leave this test empty.
    assert_eq!(checked, ["Codex", "OpenCode"]);
}

#[test]
fn both_npm_packages_of_a_harness_are_known_away_from_the_path() {
    // A project's own install, run through the link npm made in it. The first path was
    // measured on Linux; the second is the older line's in the same place.
    for exe in [
        "/work/repo/node_modules/@opencode/cli/bin/opencode.exe",
        "/work/repo/node_modules/opencode-ai/bin/opencode.exe",
    ] {
        let local = program(1, None, exe, &["./node_modules/.bin/opencode"]);
        assert_eq!(named(&[local]), Some("OpenCode"), "{exe}");
    }
}

#[test]
fn a_harness_found_through_the_path_is_known_by_its_bare_name_or_its_folder() {
    let bare = program(1, None, "/somewhere/odd/opencode", &["opencode"]);
    assert_eq!(named(&[bare]), Some("OpenCode"));
    let in_a_path_folder = program(
        1,
        None,
        "/Users/x/.local/bin/codex",
        &["/Users/x/.local/bin/codex"],
    );
    assert_eq!(named(&[in_a_path_folder]), Some("Codex"));
    // Antigravity's installer puts one native file in `~/.local/bin`: no layout, only the name.
    let agy = program(
        1,
        None,
        "/Users/x/.local/bin/agy",
        &["/Users/x/.local/bin/agy"],
    );
    assert_eq!(named(&[agy]), Some("Antigravity"));
    let bare_agy = program(1, None, "/somewhere/odd/agy", &["agy"]);
    assert_eq!(named(&[bare_agy]), Some("Antigravity"));
    let in_a_project = program(1, None, "/work/repo/bin/agy", &["/work/repo/bin/agy"]);
    assert_eq!(named(&[in_a_project]), None);
}

#[test]
fn a_program_named_like_a_harness_in_a_project_folder_is_not_one() {
    for (exe, args) in [
        // A binary of a project, run by path: not an install layout, not on the `PATH`.
        ("/work/repo/bin/opencode", &["/work/repo/bin/opencode"][..]),
        ("/work/repo/claude", &["./claude", "--serve"]),
        ("/work/codex", &["/work/codex"]),
        // A folder that only carries the product's name, away from an install layout.
        ("/Users/x/code/opencode-ai/node_modules/.bin/tsc", &["tsc"]),
        (
            "/usr/local/bin/node",
            &["node", "/Users/x/code/opencode-ai/scripts/dev.js"],
        ),
        (
            "/usr/local/bin/node",
            &["node", "/Users/x/code/cursor-agent/index.js"],
        ),
    ] {
        assert_eq!(
            named(&[program(1, None, exe, args)]),
            None,
            "{exe} {args:?}"
        );
    }
}

#[test]
fn a_host_program_runs_a_harness_only_through_an_install_layout() {
    let installed = program(
        1,
        None,
        "/usr/local/bin/node",
        &[
            "node",
            "/usr/local/lib/node_modules/@openai/codex/bin/codex.js",
        ],
    );
    assert_eq!(named(&[installed]), Some("Codex"));
    let rewritten = program(1, None, CURSOR_NODE, &["node", CURSOR_SCRIPT]);
    assert_eq!(named(&[rewritten]), Some("Cursor"));
}

#[test]
fn a_short_name_alone_is_not_a_harness() {
    let other = program(1, None, "/usr/local/bin/agent", &["agent", "--serve"]);
    assert_eq!(named(&[other]), None);
}

#[test]
fn the_programs_of_an_ordinary_terminal_are_no_harness() {
    for (exe, args) in [
        ("/bin/zsh", &["-zsh"][..]),
        ("/bin/sleep", &["sleep", "30"]),
        ("/usr/bin/vim", &["vim", "claude.md"]),
        ("/usr/bin/grep", &["grep", "codex", "notes.txt"]),
        (
            "/usr/bin/python3",
            &["python3", "probe-mcp.py", "claude-probe"],
        ),
        ("/usr/local/bin/node", &["node", "server.js"]),
        ("/usr/local/bin/node", &["node"]),
        (
            "/usr/local/bin/node",
            &["node", "--inspect", "/work/claude-notes/run.js"],
        ),
    ] {
        assert_eq!(
            named(&[program(1, None, exe, args)]),
            None,
            "{exe} {args:?}"
        );
    }
}

#[test]
fn windows_programs_are_known_by_their_layouts_and_by_the_script_node_runs() {
    let native = program(
        1,
        None,
        r"C:\Users\x\.opencode\bin\opencode.exe",
        &[r"C:\Users\x\.opencode\bin\opencode.exe"],
    );
    assert_eq!(named(&[native]), Some("OpenCode"));
    let shim = program(
        1,
        None,
        r"C:\Program Files\nodejs\node.exe",
        &[
            r"C:\Program Files\nodejs\node.exe",
            r"C:\Users\x\AppData\Roaming\npm\node_modules\@openai\codex\bin\codex.js",
            "--model",
            "x",
        ],
    );
    let programs = [shim];
    let matched = pick(&programs, &on_path).unwrap();
    assert_eq!(matched.known.name(), "Codex");
    assert!(matched.file.ends_with("codex.js"));
}

#[test]
fn a_harness_is_found_through_shells_and_never_among_its_own_children() {
    let tree = [
        program(
            1,
            None,
            r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe",
            &["powershell.exe"],
        ),
        program(
            2,
            Some(1),
            r"C:\Windows\System32\cmd.exe",
            &["cmd.exe", "/c", "codex"],
        ),
        program(
            3,
            Some(2),
            r"C:\Program Files\nodejs\node.exe",
            &["node", r"C:\n\node_modules\@openai\codex\bin\codex.js"],
        ),
        // The harness's tool server runs a script of the same product, deeper.
        program(
            4,
            Some(3),
            r"C:\Program Files\nodejs\node.exe",
            &[
                "node",
                r"C:\n\node_modules\@anthropic-ai\claude-code\cli.js",
            ],
        ),
    ];
    let matched = pick(&tree, &on_path).unwrap();
    assert_eq!((matched.known.name(), matched.program.pid), ("Codex", 3));
}

#[test]
fn a_program_between_the_shell_and_the_harness_hides_it() {
    let tree = [
        program(1, None, "/bin/zsh", &["zsh"]),
        program(2, Some(1), "/usr/bin/make", &["make", "serve"]),
        program(3, Some(2), "/x/bin/claude", &["claude"]),
    ];
    assert!(pick(&tree, &on_path).is_none());
}

#[test]
fn a_launcher_that_starts_a_harness_is_looked_through() {
    let tree = [
        program(1, None, "/bin/bash", &["bash"]),
        program(2, Some(1), "/usr/bin/env", &["env", "opencode"]),
        program(3, Some(2), "/opt/x/bin/opencode", &["opencode"]),
    ];
    let matched = pick(&tree, &on_path).unwrap();
    assert_eq!((matched.known.name(), matched.program.pid), ("OpenCode", 3));
}

#[test]
fn nothing_in_a_terminal_is_no_harness() {
    assert!(pick(&[], &on_path).is_none());
}

#[test]
fn a_version_is_read_after_the_install_layout_and_nowhere_else() {
    let claude = &KNOWN[0];
    let codex = &KNOWN[1];
    let cursor = &KNOWN[2];
    for (known, path, version) in [
        (
            claude,
            "/h/.local/share/claude/versions/2.1.325",
            Some("2.1.325"),
        ),
        (
            codex,
            "/opt/homebrew/Caskroom/codex/0.169.0/bin/codex",
            Some("0.169.0"),
        ),
        (
            cursor,
            "C:\\Users\\x\\AppData\\Local\\cursor-agent\\versions\\1.2.3-beta.1\\index.js",
            Some("1.2.3-beta.1"),
        ),
        (
            codex,
            "/h/.codex/packages/standalone/releases/0.179.0-x86_64-unknown-linux-musl/bin/codex",
            Some("0.179.0"),
        ),
        (
            codex,
            "/h/.codex/packages/standalone/releases/0.180.0-alpha.2-aarch64-apple-darwin/codex",
            Some("0.180.0-alpha.2"),
        ),
        // A node manager's folder is not the harness's version.
        (
            codex,
            "/h/.nvm/versions/node/v22.20.0/lib/node_modules/@openai/codex/bin/codex.js",
            None,
        ),
        (
            codex,
            "/h/.nvm/versions/22.20.0/lib/node_modules/@openai/codex/bin/codex.js",
            None,
        ),
        // No layout, no version.
        (codex, "/h/opencode-v2/1.2.3/bin/opencode", None),
        (codex, "/opt/homebrew/Caskroom/codex/v1.2/bin/codex", None),
    ] {
        assert_eq!(
            version_after_layout(known, path).as_deref(),
            version,
            "{path}"
        );
    }
    // A path cut where the version ends it may have lost part of it.
    let long = format!(
        "{}/.local/share/claude/versions/2.1.3",
        "d".repeat(MAX_ARGUMENT_BYTES)
    );
    assert_eq!(version_after_layout(claude, &long), None);
}

#[test]
fn an_npm_installed_harness_runs_as_node_and_the_link_it_made_in_a_path_folder() {
    // Measured on macOS and Linux: `node <the link as invoked> args`.
    let installed = program(
        1,
        None,
        "/usr/local/bin/node",
        &["node", "/Users/x/.local/bin/opencode", "--flag"],
    );
    assert_eq!(named(&[installed]), Some("OpenCode"));
    // The same name in a project folder away from the `PATH` is no harness.
    let project = program(
        1,
        None,
        "/usr/local/bin/node",
        &["node", "/work/repo/bin/opencode", "--flag"],
    );
    assert_eq!(named(&[project]), None);
    let project_js = program(
        1,
        None,
        "/usr/local/bin/node",
        &["node", "/work/repo/bin/opencode.js"],
    );
    assert_eq!(named(&[project_js]), None);
}
