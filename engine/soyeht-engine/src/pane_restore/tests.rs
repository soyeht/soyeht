//! Whatever became of the history of a pane, the engine starts (contract 07, section 5).

use crate::{
    core::Core,
    model::RunningPane,
    panes::persist_new_pane,
    ports::StorePort,
    test_panes::{connect_as, core_with_workspace, insert_agent_pane, insert_terminal_pane},
    test_paths::remove_after,
};
use serde_json::json;
use soyeht_protocol::Role;
use soyeht_ptyd::wire::{Gap, Output};
use soyeht_store::segments::Record;
use std::{
    fs,
    path::{Path, PathBuf},
};

/// The one segment file of a pane that printed little.
const FILE: &str = "0000000000000000.pty";

/// The folder of an engine that ended with two terminals, `one-pane` and `two-pane`, and the agent
/// pane `agent`, each with the output "first" and "second".
fn ended_engine(decoded: u64) -> PathBuf {
    let (mut core, root) = core_with_workspace("workspace");
    for label in ["one", "two"] {
        let id = insert_terminal_pane(&mut core, &root, label, false);
        let running = core.panes.get_mut(&id).unwrap();
        running.stored.pane.record = true;
        running.screen.recording = true;
        let stored = running.stored.clone();
        StorePort::mutate(&mut core.store, "test", &id, "seed", |change| {
            persist_new_pane(change, &stored, None)?;
            Ok((json!({}), Vec::new()))
        })
        .unwrap();
    }
    insert_agent_pane(&mut core, &root, "agent", "workspace");
    for RunningPane { screen, .. } in core.panes.values_mut() {
        screen.append_data_flushed(0, b"first".to_vec()).unwrap();
        screen.append_data_flushed(5, b"second".to_vec()).unwrap();
    }
    let mut state = core.agent_state("agent").unwrap();
    state.acknowledged_offset = decoded;
    let stored = core.panes["agent"].stored.clone();
    core.commit_agent(stored, state, Default::default(), None, json!({}))
        .unwrap();
    drop(core);
    root
}

fn folder(root: &Path, pane: &str) -> PathBuf {
    root.join("sessions").join(pane)
}

/// Changes a byte of the last record of `pane`.
fn damage(root: &Path, pane: &str) {
    let path = folder(root, pane).join(FILE);
    let mut bytes = fs::read(&path).unwrap();
    let last = bytes.len() - 5;
    bytes[last] ^= 1;
    fs::write(&path, bytes).unwrap();
}

fn output(core: &Core, pane: &str) -> Vec<u8> {
    let screen = &core.panes[pane].screen;
    let records = screen
        .read(screen.first_offset(), screen.next_offset(), 1000)
        .unwrap();
    let bytes = records.into_iter().filter_map(|record| match record {
        Record::Data { bytes, .. } => Some(bytes),
        Record::Gap { .. } => None,
    });
    bytes.collect::<Vec<_>>().concat()
}

/// The files in the folder of `pane` beside its history file.
fn set_aside(root: &Path, pane: &str) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder(root, pane)).unwrap();
    let paths = entries.map(|entry| entry.unwrap().path());
    paths.filter(|path| !path.ends_with(FILE)).collect()
}

#[test]
fn a_pane_with_damaged_history_costs_the_other_panes_nothing() {
    let root = ended_engine(0);
    damage(&root, "one-pane");
    let core = Core::open(&root).unwrap();
    assert_eq!(output(&core, "one-pane"), b"first");
    assert!(core.panes["one-pane"].screen.records());
    assert_eq!(output(&core, "two-pane"), b"firstsecond");
    assert_eq!(output(&core, "agent"), b"firstsecond");
    assert!(set_aside(&root, "two-pane").is_empty());
    remove_after(core, root);
}

/// What the supervisor answers for the output from `from` when it was told to drop the 11 bytes that
/// were decoded.
fn dropped(from: u64) -> Output {
    Output {
        from_seq: 11,
        next_seq: 11,
        end_seq: 11,
        bytes: String::new(),
        gap: Some(Gap {
            from_seq: from,
            to_seq: 11,
        }),
        exited: false,
    }
}

/// What an agent said was decoded and stored before the damage. The supervisor was told to drop it, so
/// what it answers for the end that is not in the files is a gap: the output goes on after it, at the
/// offsets the supervisor knows. (It would send again what it was not told to drop.)
#[test]
fn an_agent_whose_history_ends_before_what_it_decoded_goes_on_from_there() {
    let root = ended_engine(11);
    damage(&root, "agent");
    let mut core = Core::open(&root).unwrap();
    core.background = crate::offload::Background::inline();
    assert_eq!(core.panes["agent"].screen.next_offset(), 5);
    // It has nothing to decode again, and fails only for want of a process: also while the files end
    // before what was decoded.
    let refused = core.poll_agent("agent").unwrap_err();
    assert_eq!(refused.to_string(), "Agent process has no adopted instance");
    core.append_agent_output("agent", &dropped(5), 5).unwrap();
    core.apply_background();
    let screen = &core.panes["agent"].screen;
    assert_eq!(screen.next_offset(), 11);
    assert_eq!(
        screen.read(5, 11, 100).unwrap(),
        vec![Record::Gap { from: 5, to: 11 }]
    );
    let refused = core.poll_agent("agent").unwrap_err();
    assert_eq!(refused.to_string(), "Agent process has no adopted instance");
    // The gap is in the files, and the output goes on after it.
    let screen = &mut core.panes.get_mut("agent").unwrap().screen;
    screen.append_data_flushed(11, b"third".to_vec()).unwrap();
    drop(core);
    let core = Core::open(&root).unwrap();
    assert_eq!(output(&core, "agent"), b"firstthird");
    assert_eq!(core.panes["agent"].screen.next_offset(), 16);
    remove_after(core, root);
}

#[test]
fn the_damaged_files_of_a_pane_go_when_it_closes() {
    let root = ended_engine(0);
    let panes = ["one-pane", "agent"];
    for pane in panes {
        damage(&root, pane);
    }
    let mut core = Core::open(&root).unwrap();
    core.background = crate::offload::Background::inline();
    for pane in panes {
        let kept = folder(&root, pane).join(format!("{FILE}.damaged-1"));
        assert_eq!(set_aside(&root, pane), [kept]);
    }
    let close = |id: &str| {
        json!({"jsonrpc":"2.0","id":1,"method":"pane.close",
            "params":{"paneId":id,"idempotencyKey":id}})
    };
    let person = connect_as(&mut core, Role::HumanLocal, None);
    for pane in panes {
        core.dispatch_inline(&person, close(pane)).unwrap();
        core.apply_background();
        assert!(set_aside(&root, pane).is_empty(), "{pane}");
        assert!(folder(&root, pane).join(FILE).exists(), "{pane}");
    }
    remove_after(core, root);
}

#[test]
fn an_engine_with_no_folder_for_history_keeps_the_output_in_memory() {
    let root = ended_engine(11);
    fs::remove_dir_all(root.join("sessions")).unwrap();
    fs::write(root.join("sessions"), "a file").unwrap();
    let mut core = Core::open(&root).unwrap();
    // Nothing of what the agent said is here, and it goes on after it all the same.
    core.append_agent_output("agent", &dropped(0), 0).unwrap();
    assert_eq!(core.panes["agent"].screen.next_offset(), 11);
    let screen = &mut core.panes.get_mut("one-pane").unwrap().screen;
    assert!(screen.recording && !screen.records());
    let record = Record::Data {
        offset: 0,
        bytes: b"shown".to_vec(),
    };
    screen.append_deferred(record.into()).unwrap();
    // Nothing waits for the disk, so the supervisor may let go of it.
    let durable = screen.take_durable().unwrap();
    assert!(!durable.pending());
    assert_eq!(durable.through, 5);
    assert_eq!(output(&core, "one-pane"), b"shown");
    remove_after(core, root);
}

#[test]
fn a_restored_terminal_hides_stale_osc_state_while_the_supervisor_is_away() {
    let (mut core, root) = core_with_workspace("workspace");
    let id = insert_terminal_pane(&mut core, &root, "one", false);
    let stored = &mut core.panes.get_mut(&id).unwrap().stored;
    stored.pane.state = soyeht_protocol::PaneState::Working;
    stored.pane.source = soyeht_protocol::StateSource::Osc;
    stored.pane.confidence = 0.9;
    stored.pane.phrase = "Working".into();
    stored.pane.terminal_harness = Some(soyeht_protocol::TerminalHarness {
        id: "registry.codex-acp".into(),
        name: "Codex".into(),
        version: None,
    });
    let saved = stored.clone();
    StorePort::mutate(&mut core.store, "test", &id, "seed", |change| {
        persist_new_pane(change, &saved, None)?;
        crate::core::write_pane(change, &saved)?;
        Ok((json!({}), Vec::new()))
    })
    .unwrap();
    drop(core);

    let mut core = Core::open(&root).unwrap();
    let pane = &core.panes[&id].stored.pane;
    assert_eq!(pane.state, soyeht_protocol::PaneState::Unknown);
    assert_eq!(pane.source, soyeht_protocol::StateSource::None);
    assert_eq!(pane.confidence, 0.0);
    assert_eq!(pane.phrase, crate::terminal_status::SHELL_ACTIVE);
    assert!(pane.terminal_harness.is_some());
    remove_after(core, root);
}
