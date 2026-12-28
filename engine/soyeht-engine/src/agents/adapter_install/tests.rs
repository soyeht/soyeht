use super::*;
use crate::agents::registry::builtin_entries;
use soyeht_ptyd::wire::ProcessKind;
use std::collections::BTreeMap;

fn argv(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

fn spawn(items: &[&str]) -> Spawn {
    Spawn {
        instance_key: "adapter".into(),
        generation: 1,
        kind: ProcessKind::PipesAcp,
        cwd: "/".into(),
        argv: argv(items),
        env: BTreeMap::new(),
        cols: 80,
        rows: 24,
    }
}

fn pinned(locked: &Locked) -> String {
    format!("{}@{}", locked.package, locked.version)
}

#[test]
fn only_the_exact_pinned_launch_of_a_locked_adapter_is_installed() {
    let locked = &LOCKED[0];
    let package = pinned(locked);
    let launch = argv(&["npx", "--yes", &package, "--flag"]);
    let (found, rest) = locked_launch(&launch).unwrap();
    assert_eq!(found.name, locked.name);
    assert_eq!(rest, ["--flag"]);
    assert!(locked_launch(&argv(&["/opt/node/bin/npx", "--yes", &package])).is_some());
    for refused in [
        argv(&["npx", &package]),
        argv(&["npx", "--yes", &format!("{}@0.0.1", locked.package)]),
        argv(&["npx", "--yes", locked.package]),
        argv(&["uvx", "--yes", &package]),
        argv(&["node", "--yes", &package]),
        argv(&["npx", "--yes"]),
        argv(&[]),
    ] {
        assert!(locked_launch(&refused).is_none(), "{refused:?}");
    }
}

/// The variables the engine gives an adapter are those of its own entry of the table, and only for
/// its exact launch.
#[test]
fn only_the_launch_of_a_locked_adapter_is_given_the_variables_of_its_entry() {
    for locked in &LOCKED {
        let launch = argv(&["npx", "--yes", &pinned(locked)]);
        assert_eq!(fixed_environment(&launch), locked.environment);
        let stale = argv(&["npx", "--yes", &format!("{}@0.0.1", locked.package)]);
        assert!(fixed_environment(&stale).is_empty());
    }
    assert_eq!(
        LOCKED
            .iter()
            .flat_map(|locked| locked.environment)
            .collect::<Vec<_>>(),
        [&soyeht_ptyd::CODEX_PROMPT_SUGGESTIONS_OFF]
    );
    assert!(fixed_environment(&argv(&["npx", "--yes", "@scope/other@1.0.0"])).is_empty());
}

/// A launch saved under an older pin is not run through `npx` unlocked by a built-in pane, which
/// is what a plain `npx --yes <package>@<version>` of the locked packages would do. A custom
/// entry that names another version is its author's and starts as written.
#[test]
fn a_built_in_launch_at_another_version_is_refused_and_a_custom_one_still_starts() {
    let profile = soyeht_platform::testing::scratch_dir("adapter-stale-pin");
    for locked in &LOCKED {
        let stale = format!("{}@0.0.1", locked.package);
        assert!(locked_launch(&argv(&["npx", "--yes", &stale])).is_none());
        let launch = |id: &str| soyeht_protocol::HarnessLaunch {
            id: id.into(),
            name: "Adapter".into(),
            command: "npx".into(),
            args: argv(&["--yes", &stale]),
            version: "0.0.1".into(),
            environment: None,
        };
        let error = refuse_stale_builtin(&launch("registry.adapter")).unwrap_err();
        assert_eq!(
            errors::kind(&error),
            soyeht_protocol::ErrorKind::HarnessUnavailable
        );
        assert!(error.unstartable_reason().is_some_and(|reason| {
            reason.contains(&pinned(locked)) && reason.contains("switch this pane's harness")
        }));
        refuse_stale_builtin(&launch("custom-adapter")).unwrap();
        let custom = spawn(&["npx", "--yes", &stale, "--flag"]);
        assert_eq!(installed_spawn(&profile, custom.clone()).unwrap(), custom);
        // The locked version, another package, a package that only starts with the name, and a
        // launch that is not npx's are not this refusal's.
        for other in [
            argv(&["npx", "--yes", &pinned(locked)]),
            argv(&["npx", "--yes", "@scope/other@0.0.1"]),
            argv(&["npx", "--yes", &format!("{}-extra@0.0.1", locked.package)]),
            argv(&["uvx", "--yes", &stale]),
            argv(&["node", &stale]),
        ] {
            assert!(stale_locked_launch(&other).is_none(), "{other:?}");
        }
    }
    std::fs::remove_dir_all(profile).unwrap();
}

/// What the catalogue tells a picker before the first start: the package a built-in adapter of a
/// package runner fetches and whether the engine installs it from its lock.
#[test]
fn the_catalogue_names_the_package_of_a_runner_adapter_and_whether_it_is_locked() {
    let entries = builtin_entries().unwrap();
    let package = |id: &str| {
        let entry = entries.iter().find(|entry| entry.launch.id == id).unwrap();
        runner_package(&entry.launch)
    };
    assert_eq!(
        package("registry.claude-acp"),
        Some((
            "@agentclientprotocol/claude-agent-acp@0.100.0".to_owned(),
            true
        ))
    );
    assert_eq!(
        package("registry.codex-acp"),
        Some(("@agentclientprotocol/codex-acp@2.6.0".to_owned(), true))
    );
    // Fetched by the runner, nothing checked.
    assert_eq!(
        package("registry.gemini"),
        Some(("@google/gemini-cli@0.59.0".to_owned(), false))
    );
    assert_eq!(
        package("registry.fast-agent"),
        Some(("fast-agent-acp==0.10.1".to_owned(), false))
    );
    // Not a package runner: nothing to download.
    assert_eq!(package("registry.cursor"), None);
    assert_eq!(package("registry.opencode"), None);
    assert_eq!(package("registry.antigravity-acp"), None);
    // A custom entry runs as its author wrote it, whatever its command.
    let mut custom = entries
        .iter()
        .find(|entry| entry.launch.id == "registry.gemini")
        .unwrap()
        .launch
        .clone();
    custom.id = "custom.gemini".into();
    assert_eq!(runner_package(&custom), None);
}

/// Each lock is the lock of the package and version the registry snapshot launches, and is the
/// kind the engine installs with scripts off: a snapshot that moves on without its lock fails here
/// instead of going back to `npx`.
#[test]
fn every_lock_matches_the_registry_snapshot_and_pins_every_package_by_integrity() {
    let entries = builtin_entries().unwrap();
    for locked in &LOCKED {
        let launches = entries.iter().filter(|entry| {
            entry.launch.command == "npx"
                && entry.launch.args == ["--yes".to_owned(), pinned(locked)]
        });
        assert_eq!(launches.count(), 1, "{}", locked.package);
        let manifest: serde_json::Value = serde_json::from_str(locked.manifest).unwrap();
        assert_eq!(
            manifest["dependencies"],
            serde_json::json!({ locked.package: locked.version })
        );
        let lock: serde_json::Value = serde_json::from_str(locked.lock).unwrap();
        assert_eq!(lock["lockfileVersion"], 3);
        assert_eq!(
            lock["packages"][""]["dependencies"],
            manifest["dependencies"]
        );
        let own = &lock["packages"][format!("node_modules/{}", locked.package)];
        assert_eq!(own["version"], locked.version);
        let script = locked.entry.strip_prefix(locked.package).unwrap();
        assert!(
            own["bin"]
                .as_object()
                .unwrap()
                .values()
                .any(|bin| format!("/{}", bin.as_str().unwrap()) == script),
            "the entry is not the package's bin"
        );
        for (path, package) in lock["packages"].as_object().unwrap() {
            if path.is_empty() {
                continue;
            }
            assert!(
                package["integrity"]
                    .as_str()
                    .is_some_and(|hash| hash.starts_with("sha") && hash.len() > 80),
                "{path} has no strong integrity hash"
            );
            assert!(
                package["resolved"]
                    .as_str()
                    .is_some_and(|url| url.starts_with("https://")),
                "{path}"
            );
            // Scripts are off for these installs: a package that needs one is a decision to take.
            assert!(package["hasInstallScript"].is_null(), "{path} has a script");
        }
    }
}

#[cfg(unix)]
mod installing {
    use super::*;
    use std::{os::unix::fs::PermissionsExt, path::PathBuf};

    /// A stand-in for `npm`: it records its arguments and the folder it ran in, and lays out the
    /// tree of `locked` with `version` unless told to fail.
    struct Npm {
        program: PathBuf,
        log: PathBuf,
    }

    impl Npm {
        fn new(profile: &Path, locked: &Locked, version: &str, succeed: bool) -> Self {
            let program = profile.join("fake-npm");
            let log = profile.join("npm-calls");
            let package = locked.package;
            let script = format!(
                "#!/bin/sh\necho \"$PWD $*\" >> '{log}'\n{body}\n",
                log = log.display(),
                body = if succeed {
                    format!(
                        "mkdir -p node_modules/{package}/dist\n\
                         echo '{{\"version\":\"{version}\"}}' > node_modules/{package}/package.json\n\
                         echo '' > node_modules/{package}/dist/index.js\n\
                         echo '{{}}' > node_modules/.package-lock.json"
                    )
                } else {
                    "exit 1".to_owned()
                }
            );
            fs::write(&program, script).unwrap();
            fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
            Self { program, log }
        }

        fn calls(&self) -> Vec<String> {
            fs::read_to_string(&self.log)
                .unwrap_or_default()
                .lines()
                .map(str::to_owned)
                .collect()
        }

        fn program(&self) -> &str {
            self.program.to_str().unwrap()
        }
    }

    fn launch(locked: &Locked) -> Spawn {
        spawn(&["npx", "--yes", &pinned(locked), "--acp"])
    }

    /// Starts `locked` with `npm` and says the install was refused as an unavailable harness.
    fn refused(profile: &Path, locked: &Locked, npm: &Npm) {
        let error = installed_spawn_with(profile, launch(locked), npm.program()).unwrap_err();
        assert_eq!(
            errors::kind(&error),
            soyeht_protocol::ErrorKind::HarnessUnavailable
        );
    }

    #[test]
    fn the_first_start_installs_from_the_lock_and_later_starts_run_the_same_tree() {
        let profile = soyeht_platform::testing::scratch_dir("adapter-install");
        let locked = &LOCKED[0];
        let npm = Npm::new(&profile, locked, locked.version, true);

        let first = installed_spawn_with(&profile, launch(locked), npm.program()).unwrap();
        let entry = locked.entry_path(&locked.folder(&profile));
        assert_eq!(first.argv, ["node", entry.to_str().unwrap(), "--acp"]);
        assert!(entry.is_file());
        let calls = npm.calls();
        assert_eq!(calls.len(), 1);
        assert!(calls[0].ends_with("ci --ignore-scripts --no-audit --no-fund --loglevel=error"));
        // It ran in a folder that held only the engine's manifest and lock: nothing of a
        // repository's, and no configuration of its own.
        let folder = calls[0].split(' ').next().unwrap();
        assert!(folder.contains("installed"), "{folder}");
        let staging = locked.folder(&profile);
        assert_eq!(
            fs::read_to_string(staging.join("package-lock.json")).unwrap(),
            locked.lock
        );

        // The next start, and the one of a harness switch, find it and run no npm.
        let second = installed_spawn_with(&profile, launch(locked), npm.program()).unwrap();
        assert_eq!(second.argv, first.argv);
        assert_eq!(npm.calls().len(), 1);
        // The folder holds nothing but the tree.
        let leftovers: Vec<_> = fs::read_dir(staging.parent().unwrap())
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name())
            .collect();
        assert_eq!(leftovers.len(), 1, "{leftovers:?}");
        fs::remove_dir_all(profile).unwrap();
    }

    #[test]
    fn a_tree_that_is_not_made_from_this_lock_is_made_again() {
        let profile = soyeht_platform::testing::scratch_dir("adapter-reinstall");
        let locked = &LOCKED[1];
        let npm = Npm::new(&profile, locked, locked.version, true);
        installed_spawn_with(&profile, launch(locked), npm.program()).unwrap();
        fs::write(locked.folder(&profile).join(MARKER), "another lock").unwrap();
        installed_spawn_with(&profile, launch(locked), npm.program()).unwrap();
        assert_eq!(npm.calls().len(), 2);
        assert!(locked.installed(&locked.folder(&profile)));
        // The tree that was replaced is gone, and nothing else was left beside the new one.
        assert_eq!(entries(&locked.folder(&profile)), 1);
        fs::remove_dir_all(profile).unwrap();
    }

    /// How many entries sit beside `folder` in its parent.
    fn entries(folder: &Path) -> usize {
        fs::read_dir(folder.parent().unwrap()).unwrap().count()
    }

    #[test]
    fn a_tree_changed_after_it_was_installed_is_installed_again() {
        let profile = soyeht_platform::testing::scratch_dir("adapter-tampered");
        let locked = &LOCKED[0];
        let npm = Npm::new(&profile, locked, locked.version, true);
        installed_spawn_with(&profile, launch(locked), npm.program()).unwrap();
        let folder = locked.folder(&profile);
        let modules = folder.join("node_modules");
        let tampered = [
            locked.entry_path(&folder),
            modules.join(locked.package).join("package.json"),
            modules.join(".package-lock.json"),
        ];
        for (index, file) in tampered.iter().enumerate() {
            assert!(locked.installed(&folder), "{}", file.display());
            fs::write(file, "changed after the install").unwrap();
            assert!(
                !locked.installed(&folder),
                "{} was not noticed",
                file.display()
            );
            installed_spawn_with(&profile, launch(locked), npm.program()).unwrap();
            assert_eq!(npm.calls().len(), index + 2);
            assert!(locked.installed(&folder));
        }
        // An entry that was swapped for a link is no tree of ours either.
        let entry = locked.entry_path(&folder);
        fs::remove_file(&entry).unwrap();
        std::os::unix::fs::symlink("/bin/sh", &entry).unwrap();
        assert!(!locked.installed(&folder));
        fs::remove_dir_all(profile).unwrap();
    }

    #[test]
    fn a_failed_install_starts_nothing_and_leaves_nothing_behind() {
        for (version, succeed) in [("0.0.0", false), ("9.9.9", true)] {
            let profile = soyeht_platform::testing::scratch_dir("adapter-failed");
            let locked = &LOCKED[0];
            let npm = Npm::new(&profile, locked, version, succeed);
            refused(&profile, locked, &npm);
            assert!(!locked.folder(&profile).exists());
            let installed = locked.folder(&profile).parent().unwrap().to_owned();
            assert!(
                fs::read_dir(installed).unwrap().next().is_none(),
                "a staging folder was left"
            );
            fs::remove_dir_all(profile).unwrap();
        }
    }

    #[test]
    fn an_install_that_just_failed_is_not_run_again_by_every_pane_that_starts() {
        let profile = soyeht_platform::testing::scratch_dir("adapter-cooldown");
        let locked = &LOCKED[1];
        let npm = Npm::new(&profile, locked, locked.version, false);
        for _ in 0..5 {
            refused(&profile, locked, &npm);
        }
        assert_eq!(npm.calls().len(), 1, "npm ran again within the cooldown");
        // Once the install works (online again, past the cooldown), the next start installs.
        FAILED_AT.lock().unwrap().remove(&locked.folder(&profile));
        let working = Npm::new(&profile, locked, locked.version, true);
        installed_spawn_with(&profile, launch(locked), working.program()).unwrap();
        // The two programs log to the same file: the failed call and the one that installed.
        assert_eq!(working.calls().len(), 2);
        fs::remove_dir_all(profile).unwrap();
    }

    #[test]
    fn panes_that_start_together_wait_for_one_install_and_run_its_tree() {
        let profile = soyeht_platform::testing::scratch_dir("adapter-together");
        let locked = &LOCKED[1];
        let npm = Npm::new(&profile, locked, locked.version, true);
        let argvs: Vec<_> = std::thread::scope(|scope| {
            let starts: Vec<_> = (0..6)
                .map(|_| {
                    scope.spawn(|| {
                        installed_spawn_with(&profile, launch(locked), npm.program())
                            .unwrap()
                            .argv
                    })
                })
                .collect();
            starts
                .into_iter()
                .map(|start| start.join().unwrap())
                .collect()
        });
        assert!(argvs.windows(2).all(|pair| pair[0] == pair[1]));
        assert_eq!(npm.calls().len(), 1);
        fs::remove_dir_all(profile).unwrap();
    }

    #[test]
    fn an_install_of_one_adapter_does_not_hold_the_install_of_another() {
        let profile = soyeht_platform::testing::scratch_dir("adapter-parallel");
        let (first, second) = (&LOCKED[0], &LOCKED[1]);
        let (started, release) = (profile.join("started"), profile.join("release"));
        assert!(
            Command::new("mkfifo")
                .args([&started, &release])
                .status()
                .unwrap()
                .success()
        );
        let holder = profile.join("hold-npm");
        let script = format!(
            "#!/bin/sh\necho ready > '{started}'\nread _ < '{release}'\n\
             mkdir -p node_modules/{pkg}/dist\n\
             echo '{{\"version\":\"{ver}\"}}' > node_modules/{pkg}/package.json\n\
             echo '' > node_modules/{pkg}/dist/index.js\n\
             echo '{{}}' > node_modules/.package-lock.json\n",
            started = started.display(),
            release = release.display(),
            pkg = first.package,
            ver = first.version,
        );
        fs::write(&holder, script).unwrap();
        fs::set_permissions(&holder, fs::Permissions::from_mode(0o755)).unwrap();
        let fast = Npm::new(&profile, second, second.version, true);

        let done = std::thread::scope(|scope| {
            let holding = scope.spawn(|| {
                installed_spawn_with(&profile, launch(first), holder.to_str().unwrap()).unwrap()
            });
            // Blocks until the first adapter's stand-in is inside `stage`.
            assert_eq!(fs::read_to_string(&started).unwrap().trim(), "ready");
            // While the first is held, the second installs and finishes without sweeping it.
            let other = installed_spawn_with(&profile, launch(second), fast.program()).unwrap();
            assert!(second.installed(&second.folder(&profile)));
            fs::write(&release, "go\n").unwrap();
            (holding.join().unwrap(), other)
        });
        assert_eq!(done.0.argv[0], "node");
        assert_eq!(done.1.argv[0], "node");
        assert!(first.installed(&first.folder(&profile)));
        assert_eq!(fast.calls().len(), 1);
        fs::remove_dir_all(profile).unwrap();
    }

    #[test]
    fn what_an_install_cut_short_left_is_swept_when_the_next_one_starts() {
        let profile = soyeht_platform::testing::scratch_dir("adapter-sweep");
        let locked = &LOCKED[0];
        let npm = Npm::new(&profile, locked, locked.version, true);
        let root = locked.folder(&profile).parent().unwrap().to_owned();
        fs::create_dir_all(&root).unwrap();
        let stale = [
            root.join(format!("{}{}-old", place::STAGING, locked.name)),
            root.join(".replaced-old"),
        ];
        for folder in &stale {
            fs::create_dir_all(folder.join("node_modules")).unwrap();
            fs::write(folder.join("node_modules/file"), "left behind").unwrap();
        }
        installed_spawn_with(&profile, launch(locked), npm.program()).unwrap();
        assert!(stale.iter().all(|folder| !folder.exists()));
        assert_eq!(entries(&locked.folder(&profile)), 1);
        fs::remove_dir_all(profile).unwrap();
    }

    #[test]
    fn a_tree_is_replaced_by_moving_it_aside_and_comes_back_when_the_new_one_cannot_move_in() {
        let profile = soyeht_platform::testing::scratch_dir("adapter-replace");
        let root = profile.join("installed");
        let (folder, staging) = (root.join("tree"), root.join(".staging-tree"));
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("old"), "old tree").unwrap();
        // The staging folder is not there: the old tree must still be.
        place::replace(&staging, &folder, &root).unwrap_err();
        assert_eq!(fs::read_to_string(folder.join("old")).unwrap(), "old tree");
        assert_eq!(entries(&folder), 1);
        // With a finished staging folder, it is replaced and nothing is left beside it.
        fs::create_dir_all(&staging).unwrap();
        fs::write(staging.join("new"), "new tree").unwrap();
        place::replace(&staging, &folder, &root).unwrap();
        assert!(!folder.join("old").exists());
        assert_eq!(fs::read_to_string(folder.join("new")).unwrap(), "new tree");
        assert_eq!(entries(&folder), 1);
        fs::remove_dir_all(profile).unwrap();
    }

    #[test]
    fn another_lock_of_the_same_version_is_another_folder() {
        let profile = Path::new("/profile");
        let locked = &LOCKED[0];
        let folder = locked.folder(profile);
        let name = folder.file_name().unwrap().to_str().unwrap();
        assert!(name.starts_with(&format!("{}-{}-", locked.name, locked.version)));
        assert_eq!(
            name.len(),
            locked.name.len() + locked.version.len() + 2 + FOLDER_DIGEST_CHARS
        );
    }

    #[test]
    fn any_other_process_is_left_as_it_is_and_runs_no_npm() {
        let profile = soyeht_platform::testing::scratch_dir("adapter-other");
        let npm = Npm::new(&profile, &LOCKED[0], LOCKED[0].version, true);
        for items in [
            vec!["npx", "--yes", "some-other@1.0.0"],
            vec!["/bin/zsh", "-l"],
            vec!["uvx", "fast-agent-acp==0.10.1", "-x"],
        ] {
            let other = spawn(&items);
            let kept = installed_spawn_with(&profile, other.clone(), npm.program()).unwrap();
            assert_eq!(kept.argv, other.argv);
        }
        assert!(npm.calls().is_empty());
        fs::remove_dir_all(profile).unwrap();
    }
}

#[test]
fn npm_error_codes_become_clear_messages_without_leaking_npm_text() {
    let cases = [
        (
            "npm error code ENOTFOUND\nnpm error network /secret/path failed",
            "package registry could not be reached",
        ),
        (
            "npm ERR! code ETIMEDOUT\nnpm ERR! network timeout at /secret/path",
            "package registry could not be reached",
        ),
        (
            "npm error code EJSONPARSE\nnpm error JSON.parse /secret/path",
            "package registry could not be reached",
        ),
        (
            "npm error code Z_DATA_ERROR\nnpm error incorrect header check /secret/path",
            "package registry could not be reached",
        ),
        (
            "npm error code FETCH_ERROR\nnpm error request to /secret/path failed",
            "package registry could not be reached",
        ),
        (
            "npm error code SELF_SIGNED_CERT_IN_CHAIN\nnpm error /secret/path",
            "proxy or TLS certificate was refused",
        ),
        (
            "npm ERR! code ERR_SSL_WRONG_VERSION_NUMBER",
            "proxy or TLS certificate was refused",
        ),
        (
            "npm error code E407\nnpm error 407 Proxy Authentication Required",
            "proxy or TLS certificate was refused",
        ),
        (
            "npm error code ENOSPC\nnpm error write /secret/path",
            "disk is full",
        ),
        (
            "npm error code EINTEGRITY\nnpm error sha512 mismatch /secret/path",
            "did not match the engine's lock",
        ),
        (
            "npm error code EBADENGINE\nnpm error engine Unsupported engine",
            "Node.js version is too old",
        ),
        (
            "npm ERR! notsup Unsupported engine for pkg@1.0.0: wanted node >=20",
            "Node.js version is too old",
        ),
        (
            "npm error code EOTHER\nnpm error something in /secret/path",
            "could not be installed from the engine's lock",
        ),
    ];
    for (stderr, expected) in cases {
        let message = install_failure_message(stderr);
        assert!(message.contains(expected), "{stderr:?} -> {message:?}");
        assert!(!message.contains("/secret/path"), "{message:?}");
    }
}

#[test]
fn install_timeout_is_half_an_hour_and_reports_a_plain_sentence() {
    assert_eq!(INSTALL_TIMEOUT, Duration::from_secs(30 * 60));
    let timed_out = run_error(soyeht_process::Error::TimedOut {
        program: "npm".into(),
        after: INSTALL_TIMEOUT,
    });
    assert!(
        matches!(
            timed_out,
            Error::HarnessUnavailable(ref message)
                if message
                    == "The adapter's packages could not be installed because the download \
                        took too long. Check your network connection and try again."
        ),
        "{timed_out:?}"
    );
    let other = run_error(soyeht_process::Error::OutputTooLarge {
        program: "npm".into(),
    });
    assert!(
        matches!(
            other,
            Error::HarnessUnavailable(ref message) if message.contains("byte budget")
        ),
        "{other:?}"
    );
}

#[test]
fn forgetting_a_failure_clears_only_that_adapters_cooldown() {
    let profile = soyeht_platform::testing::scratch_dir("adapter-forget");
    let first = &LOCKED[0];
    let second = &LOCKED[1];
    remember_failure(&first.folder(&profile), true);
    remember_failure(&second.folder(&profile), true);
    let launch = soyeht_protocol::HarnessLaunch {
        id: "registry.first".into(),
        name: "First".into(),
        command: "/opt/bin/npx".into(),
        args: argv(&["--yes", &pinned(first)]),
        version: first.version.into(),
        environment: None,
    };
    forget_failure(&profile, &launch);
    assert!(recent_failure(&first.folder(&profile)).is_none());
    assert!(recent_failure(&second.folder(&profile)).is_some());
    remember_failure(&second.folder(&profile), false);
    fs::remove_dir_all(profile).unwrap();
}

#[test]
fn npm_program_finds_executable_on_search_path_or_falls_back_to_default_name() {
    let fixture = crate::agents::registry::tests::Fixture::new();
    let expected_default = if cfg!(windows) { "npm.cmd" } else { "npm" };
    assert_eq!(
        npm_program_in([fixture.0.clone()]),
        PathBuf::from(expected_default)
    );
    let installed = fixture.executable("npm");
    assert_eq!(npm_program_in([fixture.0.clone()]), installed);
}
