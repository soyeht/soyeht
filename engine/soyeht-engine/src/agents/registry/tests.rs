use super::*;
use std::fs;
use uuid::Uuid;

pub(in crate::agents) struct Fixture(pub(in crate::agents) PathBuf);

impl Fixture {
    pub(in crate::agents) fn new() -> Self {
        let path = std::env::temp_dir().join(format!("soyeht-harness-path-{}", Uuid::new_v4()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    #[cfg(unix)]
    pub(in crate::agents) fn executable(&self, name: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = self.0.join(name);
        fs::write(&path, b"#!/bin/sh\nexit 0\n").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    /// Windows runs a file by its extension, so the fixture is an `.exe` that is never run.
    #[cfg(windows)]
    pub(in crate::agents) fn executable(&self, name: &str) -> PathBuf {
        let path = self.0.join(format!("{name}.exe"));
        fs::write(&path, b"MZ").unwrap();
        path
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn embedded_catalogue_is_pinned_complete_and_contains_required_agents() {
    let entries = builtin_entries().unwrap();
    assert_eq!(entries.len(), BUILTIN_AGENT_COUNT);
    let ids = entries
        .iter()
        .map(|entry| entry.launch.id.as_str())
        .collect::<BTreeSet<_>>();
    for id in [
        "registry.claude-acp",
        "registry.codex-acp",
        "registry.cursor",
        "registry.opencode",
        "registry.antigravity-acp",
        "registry.gemini",
    ] {
        assert!(ids.contains(id));
    }
    let codex = entries
        .iter()
        .find(|entry| entry.launch.id == "registry.codex-acp")
        .unwrap();
    assert_eq!(codex.launch.command, "npx");
    assert_eq!(codex.local_commands, ["codex"]);
    assert_eq!(
        codex.launch.args,
        ["--yes", "@agentclientprotocol/codex-acp@2.6.0"]
    );
    assert!(
        codex
            .launch
            .args
            .iter()
            .all(|argument| argument != "latest")
    );
}

fn antigravity() -> RegistryEntry {
    builtin_entries()
        .unwrap()
        .into_iter()
        .find(|entry| entry.launch.id == "registry.antigravity-acp")
        .unwrap()
}

/// ADR 0192: the entry is the person's own `agy`, started as `agy acp` with nothing to download.
#[test]
fn antigravity_is_the_persons_agy_started_as_agy_acp() {
    let entry = antigravity();
    assert_eq!(entry.launch.name, "Antigravity");
    assert_eq!(entry.launch.command, "agy");
    assert_eq!(entry.launch.args, ["acp"]);
    // The version the entry was checked against (the ADR names it).
    assert_eq!(entry.launch.version, "1.5.31");
    assert_eq!(entry.support, Support::Supported);
    assert_eq!(entry.source, HarnessSource::BuiltIn);
    assert!(super::super::package_runner::package_runner(&entry.launch.command).is_none());
    // Its terminal sign-in is `agy acp --login`: the method says `--login`, the entry says `acp`.
    assert_eq!(entry.terminal_auth_prefix, ["acp"]);
    // Only this entry has a prefix: every other sign-in terminal is built as before.
    let others = builtin_entries()
        .unwrap()
        .into_iter()
        .filter(|other| other.launch.id != entry.launch.id)
        .all(|other| other.terminal_auth_prefix.is_empty());
    assert!(others);
    // The official installer's folder is searched when the launch `PATH` lacks it.
    if let Some(home) = std::env::home_dir() {
        assert!(entry.recipe_directories.contains(&home.join(".local/bin")));
    }
}

/// A fake `agy` in a folder the search covers is found and launched with `acp`, and the
/// program is not looked up through a package runner.
#[test]
fn a_fake_agy_in_a_search_folder_is_installed_and_resolved_with_its_arguments() {
    let fixture = Fixture::new();
    let mut entry = antigravity();
    entry.recipe_directories = vec![fixture.0.clone()];
    let expected = soyeht_platform::fs::canonicalize(&fixture.executable("agy")).unwrap();
    assert!(locally_installed(&entry, false));
    assert_eq!(
        find_executable("agy", [fixture.0.clone()]).map(|found| found.canonical),
        Some(expected.clone())
    );
    let launch = resolve_entry(entry).unwrap();
    // A real `agy` earlier on the launch `PATH` wins, so the folder is not asserted here;
    // the engine integration test pins it with a rig that owns the `PATH`.
    assert_eq!(
        Path::new(&launch.command)
            .file_stem()
            .and_then(|name| name.to_str()),
        Some("agy")
    );
    assert_eq!(launch.args, ["acp"]);
    assert_eq!(launch.id, "registry.antigravity-acp");
}

#[test]
fn package_runner_is_launchable_without_claiming_a_local_install() {
    let fixture = Fixture::new();
    let evidence = format!("owned-agent-{}", Uuid::new_v4());
    let runner = RegistryEntry {
        launch: HarnessLaunch {
            id: "registry.runner".into(),
            name: "Runner".into(),
            command: "npx".into(),
            args: vec!["--yes".into(), "runner@1.0.0".into()],
            version: "1.0.0".into(),
            environment: None,
        },
        source: HarnessSource::BuiltIn,
        support: Support::Experimental,
        recipe_directories: vec![fixture.0.clone()],
        local_commands: vec![evidence.clone()],
        terminal_auth_prefix: Vec::new(),
    };
    assert!(!locally_installed(&runner, false));
    fixture.executable(&evidence);
    assert!(locally_installed(&runner, false));

    let mut unowned = runner.clone();
    unowned.local_commands.clear();
    assert!(!locally_installed(&unowned, false));
}

#[test]
fn custom_entries_are_first_and_cannot_claim_builtin_or_environment_identity() {
    let fixture = Fixture::new();
    fs::write(
        fixture.0.join("harnesses.json"),
        br#"[{"id":"mine","name":"Mine","command":"mine","args":[],"version":"1"}]"#,
    )
    .unwrap();
    let entries = catalogue_entries(&fixture.0).unwrap();
    assert_eq!(entries[0].launch.id, "mine");
    assert_eq!(entries[0].source, HarnessSource::Custom);
    fs::write(
        fixture.0.join("harnesses.json"),
        br#"[{"id":"registry.cursor","name":"Mine","command":"mine","args":[],"version":"1"}]"#,
    )
    .unwrap();
    assert!(catalogue_entries(&fixture.0).is_err());
    fs::write(
        fixture.0.join("harnesses.json"),
        br#"[{"id":"mine","name":"Mine","command":"mine","args":[],"version":"1","environment":[{"key":"HOME","value":"/tmp/empty"}]}]"#,
    )
    .unwrap();
    assert!(catalogue_entries(&fixture.0).is_err());
}

#[test]
fn executable_resolution_uses_order_and_rejects_relative_paths() {
    let first = Fixture::new();
    let second = Fixture::new();
    let expected = first.executable("ordered-agent");
    let _later = second.executable("ordered-agent");
    assert_eq!(
        resolve_executable("ordered-agent", [first.0.clone(), second.0.clone()]),
        Some(expected)
    );
    assert_eq!(
        resolve_executable("nested/agent", [first.0.clone(), second.0.clone()]),
        None
    );
}

#[cfg(unix)]
#[test]
fn multi_call_symlink_keeps_its_entry_name_and_reads_digest_through_it() {
    let fixture = Fixture::new();
    let shim = fixture.executable("volta-shim");
    let link = fixture.0.join("npx");
    soyeht_platform::fs::symlink(&shim, &link).unwrap();
    let resolved = resolve_executable("npx", [fixture.0.clone()]).unwrap();
    assert_eq!(resolved, link);
    assert!(resolved.is_absolute());
    assert_eq!(
        super::super::package_runner::package_runner(resolved.to_str().unwrap()),
        Some(super::super::package_runner::PackageRunner::Npx)
    );
    assert_eq!(
        executable_digest(&resolved).unwrap(),
        executable_digest(&shim).unwrap()
    );
}

#[test]
fn an_edit_that_lost_the_race_leaves_the_registry_and_no_temporary_file() {
    let fixture = Fixture::new();
    let launch = |name: &str| HarnessLaunch {
        id: "custom-agent".into(),
        name: name.into(),
        command: fixture
            .executable("custom-agent")
            .to_string_lossy()
            .into_owned(),
        args: vec!["acp".into()],
        version: "1".into(),
        environment: None,
    };
    create_custom(&fixture.0, launch("First")).unwrap();
    let seen = custom_bytes(&fixture.0).unwrap();
    // Another writer lands between this edit's read and its commit.
    update_custom(&fixture.0, launch("Second")).unwrap();
    let entries = [launch("Third")];
    assert!(write_custom_entries(&fixture.0, seen.as_deref(), &entries).is_err());
    assert_eq!(custom_launches(&fixture.0).unwrap(), [launch("Second")]);
    let leftovers = fs::read_dir(&fixture.0)
        .unwrap()
        .filter(|entry| {
            soyeht_platform::fs::is_temporary_name(&entry.as_ref().unwrap().file_name())
        })
        .count();
    assert_eq!(leftovers, 0);
}

#[test]
fn custom_registry_is_atomic_bounded_and_rejects_identity_wrappers() {
    let fixture = Fixture::new();
    let command = fixture.executable("custom-agent");
    let launch = HarnessLaunch {
        id: "custom-agent".into(),
        name: "Custom agent".into(),
        command: command.to_string_lossy().into_owned(),
        args: vec!["acp".into()],
        version: "1".into(),
        environment: None,
    };
    assert_eq!(create_custom(&fixture.0, launch.clone()).unwrap(), launch);
    assert_eq!(
        custom_launches(&fixture.0).unwrap(),
        std::slice::from_ref(&launch)
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(fixture.0.join("harnesses.json"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    }
    assert!(
        create_custom(
            &fixture.0,
            HarnessLaunch {
                name: "Different".into(),
                ..launch.clone()
            }
        )
        .is_err()
    );
    let updated = HarnessLaunch {
        name: "Renamed".into(),
        ..launch.clone()
    };
    assert_eq!(update_custom(&fixture.0, updated.clone()).unwrap(), updated);
    assert!(remove_custom(&fixture.0, &launch.id).unwrap());
    assert!(!remove_custom(&fixture.0, &launch.id).unwrap());
    assert!(custom_launches(&fixture.0).unwrap().is_empty());

    for wrapper in ["/usr/bin/env", "/bin/sh", "/bin/zsh"] {
        let invalid = HarnessLaunch {
            id: "isolated".into(),
            name: "Isolated".into(),
            command: wrapper.into(),
            args: vec!["HOME=/tmp/empty".into(), "agent".into()],
            version: "1".into(),
            environment: None,
        };
        assert!(create_custom(&fixture.0, invalid).is_err());
    }
}

#[test]
fn custom_registry_never_follows_a_symlink() {
    let fixture = Fixture::new();
    let outside = Fixture::new();
    let target = outside.0.join("registry.json");
    fs::write(&target, b"[]").unwrap();
    soyeht_platform::fs::symlink(&target, fixture.0.join("harnesses.json")).unwrap();
    assert!(custom_launches(&fixture.0).is_err());
    assert_eq!(fs::read(target).unwrap(), b"[]");
}
