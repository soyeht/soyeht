use super::*;
use crate::{machines::Target, machines::saved::Loaded, testing::scratch};
use serde_json::json;

fn loaded(machines: Vec<Saved>) -> Loaded {
    Loaded {
        machines,
        foreign: Vec::new(),
        intact: true,
    }
}

fn ssh(name: &str, host: &str) -> Saved {
    let route = Route::Ssh {
        target: Target::parse(host).unwrap(),
    };
    Saved::new(name, route)
}

fn paired(name: &str) -> Saved {
    let credential = crate::device::Credential::from_json(
        r#"{"engine_id":"x","device_id":"d","address":"100.64.0.1:7843","token":"t","key":"k"}"#,
    )
    .unwrap();
    Saved::new(name, Route::Paired { credential })
}

fn admitted(verdict: &Verdict) -> bool {
    verdict.admission == Admission::Admit
}

#[test]
fn the_first_answer_is_recorded_and_the_same_one_is_admitted_after() {
    let directory = scratch("registry-first");
    let machine = ssh("box", "ana@box");
    let id = machine.id.clone();
    let mut registry = Registry::new(directory.clone(), loaded(vec![machine]));
    assert!(admitted(&registry.admit(&id, "e1")));
    assert!(admitted(&registry.admit(&id, "e1")));
    // A later start of the client reads the id from the file.
    let kept = Saved::load(&directory);
    assert_eq!(kept.machines[0].engine_id.as_deref(), Some("e1"));
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn an_engine_two_machines_name_is_given_once_by_the_paired_one_and_one_never_met_by_none() {
    let directory = scratch("registry-engines");
    let (route, pair, unmet) = (ssh("route", "a"), paired("pair"), ssh("unmet", "b"));
    let ids = (route.id.clone(), pair.id.clone());
    let mut registry = Registry::new(directory.clone(), loaded(vec![route, pair, unmet]));
    // A paired machine has the engine its link named before it answers.
    let paired_one = (ids.1, "x".to_owned());
    assert_eq!(registry.engines(), std::slice::from_ref(&paired_one));
    // An `ssh` route that says it is that engine is not a second one, and one of its own is.
    registry.confirm(&ids.0, "x");
    assert_eq!(registry.engines(), std::slice::from_ref(&paired_one));
    registry.confirm(&ids.0, "y");
    assert_eq!(registry.engines(), [(ids.0, "y".to_owned()), paired_one]);
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn another_engine_at_a_saved_machine_is_held_as_changed_until_the_person_confirms() {
    let directory = scratch("registry-changed");
    let mut machine = ssh("box", "box");
    machine.engine_id = Some("old".into());
    let id = machine.id.clone();
    let mut registry = Registry::new(directory.clone(), loaded(vec![machine]));
    let verdict = registry.admit(&id, "new");
    assert_eq!(
        verdict.admission,
        Admission::Hold(Held::Changed {
            recorded: "old".into(),
            answered: "new".into()
        })
    );
    // Nothing was recorded by being refused.
    assert_eq!(
        registry.saved().next().unwrap().engine_id.as_deref(),
        Some("old")
    );
    assert_eq!(registry.confirm(&id, "new").as_deref(), Some("old"));
    assert!(admitted(&registry.admit(&id, "new")));
    assert_eq!(
        Saved::load(&directory).machines[0].engine_id.as_deref(),
        Some("new")
    );
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn a_machine_that_answers_with_the_local_engines_id_is_the_one_closed() {
    let directory = scratch("registry-local");
    let machine = ssh("box", "box");
    let id = machine.id.clone();
    let mut registry = Registry::new(directory.clone(), loaded(vec![machine]));
    assert!(admitted(&registry.admit(&MachineId::local(), "mine")));
    assert_eq!(
        registry.admit(&id, "mine").admission,
        Admission::Hold(Held::SameEngine)
    );
    // The id the refused route claimed is not kept for it.
    assert_eq!(
        Saved::load(&directory)
            .machines
            .first()
            .and_then(|m| m.engine_id.clone()),
        None
    );
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn an_ssh_route_yields_to_the_local_engine_and_to_the_engine_a_paired_link_named() {
    let directory = scratch("registry-displaced");
    let (via_ssh, via_pairing) = (ssh("box", "box"), paired("mac"));
    let ssh_id = via_ssh.id.clone();
    let mut registry = Registry::new(directory.clone(), loaded(vec![via_ssh, via_pairing]));
    // The paired machine holds the engine its link named from the start, so an ssh route that
    // answers with it is the one closed.
    assert_eq!(
        registry.admit(&ssh_id, "x").admission,
        Admission::Hold(Held::SameEngine)
    );
    // The local engine displaces an ssh route that was connected first, and the route is refused
    // when it dials again.
    assert!(admitted(&registry.admit(&ssh_id, "y")));
    let verdict = registry.admit(&MachineId::local(), "y");
    assert!(admitted(&verdict));
    assert_eq!(verdict.displaced, vec![ssh_id.clone()]);
    assert_eq!(
        registry.admit(&ssh_id, "y").admission,
        Admission::Hold(Held::SameEngine)
    );
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn of_two_ssh_routes_to_one_engine_the_later_is_closed_until_the_first_is_removed() {
    let directory = scratch("registry-two");
    let (first, second) = (ssh("a", "a-box"), ssh("b", "b-box"));
    let (first_id, second_id) = (first.id.clone(), second.id.clone());
    let mut registry = Registry::new(directory.clone(), loaded(vec![first, second]));
    assert!(admitted(&registry.admit(&first_id, "x")));
    assert_eq!(
        registry.admit(&second_id, "x").admission,
        Admission::Hold(Held::SameEngine)
    );
    registry.remove(&first_id);
    assert!(admitted(&registry.admit(&second_id, "x")));
    assert_eq!(Saved::load(&directory).machines.len(), 1);
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn an_engine_at_a_paired_address_is_compared_with_the_link_and_never_recorded_held_or_displacing() {
    let directory = scratch("registry-paired");
    let (via_ssh, via_pairing) = (ssh("box", "box"), paired("mac"));
    let (ssh_id, paired_id) = (via_ssh.id.clone(), via_pairing.id.clone());
    let mut registry = Registry::new(directory.clone(), loaded(vec![via_ssh, via_pairing]));
    assert!(admitted(&registry.admit(&ssh_id, "evil")));
    // The link named `x`: another engine answering is not held for the person, who could not
    // confirm it: it goes on to the proof it fails (`NotPairedEngine`, dialled again by the timer),
    // is not recorded, and the ssh route that holds `evil` is left alone.
    let verdict = registry.admit(&paired_id, "evil");
    assert!(admitted(&verdict));
    assert!(verdict.displaced.is_empty());
    assert_eq!(registry.confirm(&paired_id, "evil"), None);
    assert!(admitted(&registry.admit(&paired_id, "x")));
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn records_this_version_cannot_read_are_written_back_and_an_unreadable_file_is_not_written_over() {
    let directory = scratch("registry-foreign");
    let unknown = json!({"id": "x", "name": "n", "route": "carrier-pigeon"});
    let mut registry = Registry::new(
        directory.clone(),
        Loaded {
            machines: Vec::new(),
            foreign: vec![unknown],
            intact: true,
        },
    );
    registry.add(ssh("box", "box"));
    let kept = Saved::load(&directory);
    assert_eq!((kept.machines.len(), kept.foreign.len()), (1, 1));

    std::fs::write(directory.join("machines.json"), "{not json").unwrap();
    let mut registry = Registry::new(directory.clone(), Saved::load(&directory));
    registry.add(ssh("other", "other-box"));
    assert_eq!(
        std::fs::read_to_string(directory.join("machines.json")).unwrap(),
        "{not json"
    );
    std::fs::remove_dir_all(directory).unwrap();
}
