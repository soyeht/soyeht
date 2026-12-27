//! The npm installs as they were measured on Linux on 2026-12-22, with invented folders: the paths
//! of the foreground process of a real pane, and what the manifests of the packages say. macOS and
//! Windows were not measured: the names of their packages are those of the maker's own manifest.

use super::super::harnesses::{pick, sample};
use super::*;
use crate::test_paths::{Folder, rooted_text, scratch_folder};
use std::path::PathBuf;

/// The systems the maker's manifest lists a package for. Each is published under the name of the
/// harness's own package, with the system in its version: that is read in the registry's manifest of
/// it, not in an installed folder.
const SYSTEMS: [&str; 6] = [
    "linux-x64",
    "linux-arm64",
    "darwin-x64",
    "darwin-arm64",
    "win32-x64",
    "win32-arm64",
];

/// A folder of installs. Each file of a package is only named, since none is run or read.
struct Machine(Folder);

impl Machine {
    fn new() -> Self {
        Self(scratch_folder("npm-install"))
    }

    /// A package at `folder` whose manifest says `version`, with entries of the real ones beside it.
    fn package(&self, folder: &str, name: &str, version: &str) -> PathBuf {
        self.manifest(
            folder,
            &format!(
                r#"{{"name":"{name}","version":"{version}","type":"module","engines":{{"node":">=16"}}}}"#
            ),
        )
    }

    fn manifest(&self, folder: &str, text: &str) -> PathBuf {
        let folder = self.0.join(folder);
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("package.json");
        std::fs::write(&file, text).unwrap();
        file
    }

    fn path(&self, file: &str) -> String {
        self.0.join(file).to_string_lossy().into_owned()
    }
}

/// The process of the harness that `exe` with `args` is, as a scan makes it.
fn packaged(pid: u32, exe: &str, args: &[&str]) -> Option<Packaged> {
    let programs = [sample(pid, None, exe, args)];
    pick(&programs, &|folder| folder.ends_with("/npm/bin/"))?.packaged()
}

fn version(exe: &str, args: &[&str]) -> Option<String> {
    packaged(1, exe, args)?.told()
}

#[test]
fn an_install_whose_path_holds_the_package_has_the_version_of_its_manifest() {
    let machine = Machine::new();
    for (package, file, command, release) in [
        (
            "@anthropic-ai/claude-code",
            "bin/claude.exe",
            "claude",
            "2.1.354",
        ),
        ("@opencode/cli", "bin/opencode.exe", "opencode", "2.2.5"),
        // The older line of the same harness, not seen running.
        ("opencode-ai", "bin/opencode.exe", "opencode", "1.19.6"),
    ] {
        // Installed for the person, and in a project (`./node_modules/.bin/...`).
        for modules in ["npm/lib/node_modules", "work/node_modules"] {
            let folder = format!("{modules}/{package}");
            machine.package(&folder, package, release);
            let exe = machine.path(&format!("{folder}/{file}"));
            let local = format!("./node_modules/.bin/{command}");
            for launched in [command, &local] {
                let read = version(&exe, &[launched]);
                assert_eq!(read.as_deref(), Some(release), "{package} {launched}");
            }
        }
    }
}

#[test]
fn the_package_of_a_system_inside_the_harnesss_own_is_not_the_one_that_says_the_version() {
    let machine = Machine::new();
    let own = "npm/lib/node_modules/@openai/codex";
    let system = format!("{own}/node_modules/@openai/codex-linux-x64");
    machine.package(own, "@openai/codex", "0.179.0");
    // The nearest manifest: read by mistake it would say another version.
    machine.package(&system, "@openai/codex", "0.178.0-linux-x64");
    let exe = machine.path(&format!(
        "{system}/vendor/x86_64-unknown-linux-musl/bin/codex"
    ));
    assert_eq!(version(&exe, &[&exe]).as_deref(), Some("0.179.0"));
}

#[test]
fn a_projects_package_of_each_system_is_the_harness_with_the_ending_cut_off() {
    let machine = Machine::new();
    for system in SYSTEMS {
        for release in ["0.179.0", "0.180.0-alpha.3"] {
            let folder = format!("work/node_modules/@openai/codex-{system}");
            machine.package(&folder, "@openai/codex", &format!("{release}-{system}"));
            let exe = machine.path(&format!("{folder}/vendor/any/bin/codex"));
            assert_eq!(version(&exe, &[&exe]).as_deref(), Some(release), "{system}");
        }
    }
}

/// `node` and the link npm made in a folder of the `PATH`, as the oldest Node measured runs it.
#[cfg(unix)]
#[test]
fn a_link_that_node_runs_is_followed_to_the_package() {
    let machine = Machine::new();
    machine.package(
        "npm/lib/node_modules/@openai/codex/bin",
        "none",
        "9.9.9-nearest",
    );
    machine.package(
        "npm/lib/node_modules/@openai/codex",
        "@openai/codex",
        "0.179.0",
    );
    std::fs::write(
        machine
            .0
            .join("npm/lib/node_modules/@openai/codex/bin/codex.js"),
        "",
    )
    .unwrap();
    std::fs::create_dir_all(machine.0.join("npm/bin")).unwrap();
    let link = machine.path("npm/bin/codex");
    soyeht_platform::fs::symlink("../lib/node_modules/@openai/codex/bin/codex.js", &link).unwrap();
    let node = "/usr/local/bin/node";
    let read = version(node, &["node", &link, "--no-daemon"]);
    assert_eq!(read.as_deref(), Some("0.179.0"));

    // A script of that name that is no link to the package has no version, and is no failure.
    std::fs::write(machine.0.join("npm/bin/claude"), "").unwrap();
    let script = machine.path("npm/bin/claude");
    let process = packaged(1, node, &["node", &script]).unwrap();
    assert!(process.version().unwrap().is_none());
}

#[test]
fn a_path_that_leads_nowhere_known_is_not_read() {
    let node = "/usr/local/bin/node";
    // Relative to a folder that is not known; it must not be looked for in the engine's own.
    let relative = "./node_modules/@openai/codex/bin/codex.js";
    assert!(packaged(1, node, &["node", relative]).is_none());
    // A link whose path was cut short.
    let cut = format!("/{}/npm/bin/codex", "d".repeat(MAX_ARGUMENT_BYTES));
    assert!(packaged(1, node, &["node", &cut]).is_none());
    // The supervisor could not say the executable: a file that no interpreter runs is no link.
    let mut unsaid = sample(1, None, "", &["/home/x/npm/bin/codex"]);
    unsaid.executable = None;
    let programs = [unsaid];
    let found = pick(&programs, &|folder| folder.ends_with("/npm/bin/")).unwrap();
    assert!(found.packaged().is_none());
    // No package: a native file on the `PATH`, and a harness that is never an npm package.
    for command in ["codex", "agy"] {
        let native = format!("/home/x/npm/bin/{command}");
        assert!(packaged(1, &native, &[&native]).is_none(), "{command}");
    }
}

#[test]
fn a_manifest_that_says_no_version_gives_none() {
    let machine = Machine::new();
    let folder = "work/node_modules/@opencode/cli";
    let exe = machine.path(&format!("{folder}/bin/opencode.exe"));
    let read = || version(&exe, &["opencode"]);
    assert_eq!(read(), None, "there is no manifest");
    let long = format!(r#"{{"version":"1.2.3-{}"}}"#, "a".repeat(80));
    let large = format!(r#"{{"version":"1.2.3"}}{}"#, " ".repeat(70_000));
    for written in [
        "",
        "not json",
        r#"{"name":"@opencode/cli"}"#,
        r#"{"version":123}"#,
        r#"{"version":"latest"}"#,
        r#"{"version":"1.2.3; echo x"}"#,
        r#"{"version":"1.2.3\nrm"}"#,
        &long,
        &large,
    ] {
        machine.manifest(folder, written);
        assert_eq!(read(), None, "{:.60}", written);
    }
    machine.manifest(folder, r#"{"version":"1.2.3"}"#);
    assert_eq!(read().as_deref(), Some("1.2.3"));
}

#[test]
fn a_manifest_is_read_once_for_a_process_and_again_for_another() {
    let of = |instance: &str, pid| {
        let exe = rooted_text("/w/node_modules/@opencode/cli/bin/opencode.exe");
        Process::new(instance, packaged(pid, &exe, &["opencode"]).unwrap())
    };
    let first = of("a", 1);
    let mut versions = Versions::default();
    assert_eq!(versions.seen("pane", Some(first.clone())), None);
    assert!(versions.unread("pane") == Some(&first));
    // None is remembered too: a missing manifest is not looked for at every scan.
    assert!(versions.read("pane", &first, None));
    assert_eq!(versions.seen("pane", Some(first.clone())), None);
    assert!(versions.unread("pane").is_none());
    // The same id under another shell, and another process, are read.
    for next in [of("b", 1), of("b", 2)] {
        assert_eq!(versions.seen("pane", Some(next.clone())), None);
        assert!(versions.unread("pane") == Some(&next));
        // What is said of the one before it comes too late.
        assert!(!versions.read("pane", &first, Some("1.0.0".into())));
        assert!(versions.unread("pane") == Some(&next));
        assert!(versions.read("pane", &next, Some("2.2.5".into())));
        let seen = versions.seen("pane", Some(next));
        assert_eq!(seen.as_deref(), Some("2.2.5"));
    }
    // One that left before its manifest was read is not read, and is not shown for what came.
    let left = of("b", 3);
    versions.seen("pane", Some(left.clone()));
    assert_eq!(versions.seen("pane", None), None);
    assert!(versions.unread("pane").is_none());
    assert!(!versions.read("pane", &left, Some("2.2.5".into())));
    assert_eq!(
        versions.seen("pane", Some(left)).as_deref(),
        Some("2.2.5"),
        "it came back"
    );
    versions.forget("pane");
    assert!(versions.0.is_empty());
}
