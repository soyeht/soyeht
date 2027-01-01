use super::*;
use soyeht_protocol::ErrorKind;
#[test]
fn catalogue_pages_preserve_large_entries_and_reject_changed_cursors() {
    let items = (0..5)
        .map(|n| json!({"id":n,"text":"x".repeat(400_000)}))
        .collect::<Vec<_>>();
    let first = page(items.clone(), json!({}), &json!({})).unwrap();
    assert!(serde_json::to_vec(&first).unwrap().len() <= limits::JSON_BYTES);
    assert_eq!(first["items"].as_array().unwrap().len(), 2);
    let second = page(
        items.clone(),
        json!({}),
        &json!({"cursor":first["nextCursor"]}),
    )
    .unwrap();
    assert_eq!(second["items"][0]["id"], 2);
    let mut changed = items;
    changed[0]["text"] = json!("changed");
    assert_eq!(
        errors::kind(
            &page(changed, json!({}), &json!({"cursor":first["nextCursor"]})).unwrap_err()
        ),
        ErrorKind::ResyncRequired
    );
}

#[cfg(unix)]
#[test]
fn model_list_reads_an_executable_only_for_a_harness_with_a_live_session() {
    use std::os::unix::fs::PermissionsExt;
    let directory =
        std::env::temp_dir().join(format!("soyeht-model-list-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&directory).unwrap();
    // Executable but unreadable: resolving it works, hashing it cannot.
    let executable = directory.join("agent");
    std::fs::write(&executable, b"#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o111)).unwrap();
    let launch = soyeht_protocol::HarnessLaunch {
        id: "slow-disk".into(),
        name: "Slow disk".into(),
        command: executable.to_str().unwrap().into(),
        args: vec![],
        version: "1".into(),
        environment: None,
    };
    registry::create_custom(&directory, launch).unwrap();
    let params = json!({"harness":"slow-disk"});

    let idle = prepare_catalog(directory.clone(), "model.list", &params, BTreeSet::new());
    assert!(matches!(
        idle.unwrap(),
        PreparedCatalog::Model { prepared: None, .. }
    ));

    let with_session = BTreeSet::from(["slow-disk".to_owned()]);
    let can_read = std::fs::File::open(&executable).is_ok();
    let live = prepare_catalog(directory.clone(), "model.list", &params, with_session);
    if can_read {
        // Privileged runs (root) read a mode 0o111 file, so the unreadable-file
        // failure cannot be produced here. Say so instead of passing silently.
        eprintln!("skipped: this user reads mode 0o111 files, so hashing cannot fail");
        assert!(live.is_ok(), "a readable executable is hashed");
    } else {
        assert!(live.is_err(), "an unreadable executable cannot be hashed");
    }

    let unknown = prepare_catalog(
        directory.clone(),
        "model.list",
        &json!({"harness":"nope"}),
        BTreeSet::new(),
    );
    assert!(unknown.is_err());
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn model_list_for_an_idle_harness_is_not_probed_and_empty() {
    let directory =
        std::env::temp_dir().join(format!("soyeht-model-idle-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&directory).unwrap();
    let core = Core::open(&directory).unwrap();
    let params = json!({"harness":"registry.claude-acp"});
    let prepared = PreparedCatalog::Model {
        harness: "registry.claude-acp".into(),
        prepared: None,
    };
    let listed = core.agent_catalog_prepared(prepared, &params).unwrap();
    assert_eq!(listed["source"], "not_probed");
    assert_eq!(listed["items"], json!([]));
    drop(core);
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn harness_list_names_harnesses_with_the_label_panes_are_named_after() {
    let directory =
        std::env::temp_dir().join(format!("soyeht-harness-label-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&directory).unwrap();
    let core = Core::open(&directory).unwrap();
    let prepared = prepare_catalog(
        directory.clone(),
        "harness.list",
        &json!({}),
        BTreeSet::new(),
    )
    .unwrap();
    let listed = core.agent_catalog_prepared(prepared, &json!({})).unwrap();
    let entries = registry::catalogue_entries(&directory).unwrap();
    let claude = entries
        .iter()
        .find(|entry| entry.launch.id == "registry.claude-acp")
        .unwrap();
    let item = listed["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == "registry.claude-acp")
        .unwrap();
    // The registry calls the adapter "Claude Agent"; panes and pickers say "Claude".
    assert_eq!(claude.launch.name, "Claude Agent");
    assert_eq!(
        item["name"],
        super::super::naming::harness_label(&claude.launch)
    );
    assert_eq!(item["name"], "Claude");
    drop(core);
    std::fs::remove_dir_all(directory).unwrap();
}

/// `harness.list` lists only the checked harnesses, so only a test reaches the catalogue
/// item of one it does not check: the package its first start downloads unchecked, and the
/// stored acknowledgement that ends the notice about it.
#[test]
fn harness_info_shows_an_unacknowledged_registry_package_and_the_acknowledgement_ends_it() {
    let directory =
        std::env::temp_dir().join(format!("soyeht-harness-package-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&directory).unwrap();
    let mut core = Core::open(&directory).unwrap();
    let entry = registry::builtin_entries()
        .unwrap()
        .into_iter()
        .find(|entry| entry.launch.id == "registry.gemini")
        .unwrap();
    let (package, locked) = super::super::adapter_install::runner_package(&entry.launch).unwrap();
    assert!(!locked);
    // `prepare_catalog` resolves the command on this host's `PATH`, which only decides
    // "available"; the resolved launch is given directly so that the notice under test is
    // exercised on a host without the package runner too.
    let prepared = |entry: &registry::RegistryEntry| PreparedHarness {
        entry: entry.clone(),
        resolved: Some(entry.launch.clone()),
        prepared: None,
        installed_without_success: registry::locally_installed(entry, false),
        installed_with_success: registry::locally_installed(entry, true),
        starts_in_terminal: false,
    };

    let before = harness_info(&core, prepared(&entry), false).unwrap();
    assert_eq!(before["package"], json!(&package));
    assert_eq!(before["packageLocked"], json!(false));
    assert_eq!(
        before["setupReason"],
        json!(HarnessSetupReason::RegistryPackageUnverified)
    );

    crate::ports::StorePort::mutate(&mut core.store, "test", &package, &package, |change| {
        soyeht_store::adapter_acknowledgement::acknowledge(change, &package, 1)?;
        Ok((json!({}), Vec::new()))
    })
    .unwrap();

    let after = harness_info(&core, prepared(&entry), false).unwrap();
    assert_eq!(after["package"], json!(&package));
    assert_eq!(after["packageLocked"], json!(false));
    // With the exact package acknowledged, the unacknowledged download no longer is what
    // the item reports: nothing was recorded about this harness yet, so it is only unchecked.
    assert_eq!(
        after["setupReason"],
        json!(HarnessSetupReason::NeverStarted)
    );
    crate::test_paths::remove_after(core, directory);
}

/// The flag is looked up off the Core lock, with the rest of what is prepared, and sent as found.
#[test]
fn harness_info_says_what_was_prepared_about_a_terminal() {
    let directory =
        std::env::temp_dir().join(format!("soyeht-harness-terminal-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&directory).unwrap();
    let core = Core::open(&directory).unwrap();
    let entry = registry::builtin_entries()
        .unwrap()
        .into_iter()
        .find(|entry| entry.launch.id == "registry.claude-acp")
        .unwrap();
    for starts_in_terminal in [true, false] {
        let prepared = PreparedHarness {
            entry: entry.clone(),
            resolved: None,
            prepared: None,
            installed_without_success: false,
            installed_with_success: false,
            starts_in_terminal,
        };
        let item = harness_info(&core, prepared, false).unwrap();
        assert_eq!(item["startsInTerminal"], json!(starts_in_terminal));
    }
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn only_the_five_listed_harnesses_are_supported_and_they_are_the_readiness_table() {
    let supported = registry::builtin_entries()
        .unwrap()
        .into_iter()
        .filter(|entry| entry.support == registry::Support::Supported)
        .map(|entry| entry.launch.id)
        .collect::<BTreeSet<_>>();
    let readiness = soyeht_protocol::readiness::HARNESSES
        .iter()
        .map(|harness| harness.id.to_owned())
        .collect::<BTreeSet<_>>();
    assert_eq!(supported, readiness);
    assert_eq!(supported.len(), 5);
}

#[test]
fn an_unchecked_harness_is_not_listed_for_a_new_pane_but_still_resolves_for_a_bound_one() {
    let directory =
        std::env::temp_dir().join(format!("soyeht-harness-support-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&directory).unwrap();
    std::fs::write(
        directory.join("harnesses.json"),
        br#"[{"id":"mine","name":"Mine","command":"mine","args":[],"version":"1"}]"#,
    )
    .unwrap();
    let listed = registry::listed_entries(&directory)
        .unwrap()
        .into_iter()
        .map(|entry| entry.launch.id)
        .collect::<BTreeSet<_>>();
    // A custom entry is listed; the unchecked built-in ones are not.
    assert!(listed.contains("mine"));
    assert!(listed.contains("registry.opencode"));
    // Antigravity takes the place the Gemini command line had; Gemini stays an ordinary entry
    // that no picker offers (ADR 0192).
    assert!(listed.contains("registry.antigravity-acp"));
    assert!(!listed.contains("registry.gemini"));
    assert_eq!(listed.len(), 6);
    // Every lookup by id, which a restored pane or a model list uses, reads the whole catalogue.
    let all = registry::entries(&directory).unwrap();
    assert!(all.iter().any(|launch| launch.id == "registry.gemini"));
    assert_eq!(all.len(), registry::builtin_entries().unwrap().len() + 1);
    std::fs::remove_dir_all(directory).unwrap();
}

fn model_options() -> soyeht_acp::config::Options {
    soyeht_acp::config::Options::from_response(&json!({"configOptions":[{
        "id":"model","name":"Model","category":"model","type":"select","currentValue":"m1",
        "options":[{"value":"m1","name":"M1"}]
    }]}))
    .unwrap()
}

#[test]
fn closed_agent_phase_does_not_mark_harness_setup_failed_while_keeping_options() {
    let (mut core, root) = crate::test_panes::core_with_agent(&[]);
    let launch = crate::test_panes::ready_agent_state().launch;
    registry::create_custom(&root, launch.clone()).unwrap();
    let entry = registry::listed_entries(&root)
        .unwrap()
        .into_iter()
        .find(|entry| entry.launch.id == "test")
        .unwrap();
    let agent = core.agents.get_mut("agent").unwrap();
    agent.state.phase = Phase::Faulted;
    agent.state.options = model_options();
    core.panes.get_mut("agent").unwrap().stored.closed = true;

    let prepared = PreparedHarness {
        entry: entry.clone(),
        resolved: Some(launch.clone()),
        prepared: Some((launch, "digest".into())),
        installed_without_success: true,
        installed_with_success: true,
        starts_in_terminal: false,
    };
    let item = harness_info(&core, prepared, false).unwrap();
    assert_eq!(item["setupState"], json!(HarnessSetupState::NotChecked));
    assert_eq!(item["setupReason"], json!(HarnessSetupReason::NeverStarted));
    assert_eq!(item["options"].as_array().unwrap().len(), 1);

    let probe = SetupProbe {
        entry,
        resolved: true,
        installed: (true, true),
    };
    assert_eq!(
        core.setup_state_of(&probe).unwrap(),
        HarnessSetupState::NotChecked
    );
    crate::test_paths::remove_after(core, root);
}

#[test]
fn unprobed_pane_is_not_probed_in_model_list_while_pane_id_keeps_native_session() {
    let (core, root) = crate::test_panes::core_with_agent(&[]);
    let launch = crate::test_panes::ready_agent_state().launch;
    let prepared = PreparedCatalog::Model {
        harness: "test".into(),
        prepared: Some((launch, "digest".into())),
    };
    let without_pane = core
        .agent_catalog_prepared(prepared, &json!({"harness": "test"}))
        .unwrap();
    assert_eq!(without_pane["source"], "not_probed");
    assert_eq!(without_pane["items"], json!([]));

    let with_pane = core
        .agent_catalog_prepared(
            PreparedCatalog::Model {
                harness: "test".into(),
                prepared: None,
            },
            &json!({"harness": "test", "paneId": "agent"}),
        )
        .unwrap();
    assert_eq!(with_pane["source"], "native_session");
    assert_eq!(with_pane["items"], json!([]));

    let mut probed = crate::test_panes::ready_agent_state();
    probed.last_update_ms = 10;
    probed.options = model_options();
    let mut opening = crate::test_panes::ready_agent_state();
    opening.phase = Phase::Opening;
    opening.last_update_ms = 20;
    let key = (probed.launch.clone(), probed.binary_digest.clone());
    let chosen = latest_options([&probed, &opening], Some(&key)).unwrap();
    assert_eq!(chosen.len(), 1);
    assert_eq!(chosen[0].id, "model");
    crate::test_paths::remove_after(core, root);
}

#[test]
fn an_effort_named_so_without_a_category_is_kept_for_the_next_session() {
    let options = soyeht_acp::config::Options::from_response(&json!({"configOptions": [{
        "id": "effort", "name": "Effort", "type": "select", "currentValue": "high",
        "options": [{"value": "low", "name": "Low"}, {"value": "high", "name": "High"}]
    }]}))
    .unwrap();
    let mut state = crate::test_panes::ready_agent_state();
    state.options = options.clone();
    crate::agents::configuration::keep_model_and_effort(&mut state, &options);
    assert!(state.requested_options.contains_key("effort"));
    // Whatever key found the option, its answer ends that request: none is asked for for ever.
    state.options.values[0].category = Some("model".into());
    let (options, effort) = (
        state.options.clone(),
        state.requested_options["effort"].clone(),
    );
    state.requested_options.insert("model".into(), effort);
    crate::agents::configuration::confirmed(&mut state, options, "effort");
    assert!(state.requested_options.is_empty());
}
