use super::*;
use crate::{machines::Target, testing::scratch};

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
    let mut registry = Registry::new(directory.clone(), vec![machine]);
    assert!(admitted(&registry.admit(&id, "e1")));
    assert!(admitted(&registry.admit(&id, "e1")));
    // A later start of the client reads the id from the file.
    let kept = Saved::load(&directory);
    assert_eq!(kept[0].engine_id.as_deref(), Some("e1"));
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn another_engine_at_a_saved_machine_is_held_as_changed_until_the_person_confirms() {
    let directory = scratch("registry-changed");
    let mut machine = ssh("box", "box");
    machine.engine_id = Some("old".into());
    let id = machine.id.clone();
    let mut registry = Registry::new(directory.clone(), vec![machine]);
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
    assert_eq!(Saved::load(&directory)[0].engine_id.as_deref(), Some("new"));
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn a_machine_that_answers_with_the_local_engines_id_is_the_one_closed() {
    let directory = scratch("registry-local");
    let machine = ssh("box", "box");
    let id = machine.id.clone();
    let mut registry = Registry::new(directory.clone(), vec![machine]);
    assert!(admitted(&registry.admit(&MachineId::local(), "mine")));
    assert_eq!(
        registry.admit(&id, "mine").admission,
        Admission::Hold(Held::SameEngine)
    );
    // The id the refused route claimed is not kept for it.
    assert_eq!(
        Saved::load(&directory)
            .first()
            .and_then(|m| m.engine_id.clone()),
        None
    );
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn an_ssh_route_that_was_first_is_displaced_by_the_local_engine_and_by_a_paired_one() {
    let directory = scratch("registry-displaced");
    let (via_ssh, via_pairing) = (ssh("box", "box"), paired("mac"));
    let (ssh_id, paired_id) = (via_ssh.id.clone(), via_pairing.id.clone());
    let mut registry = Registry::new(directory.clone(), vec![via_ssh, via_pairing]);
    assert!(admitted(&registry.admit(&ssh_id, "same")));
    let verdict = registry.admit(&paired_id, "same");
    assert!(admitted(&verdict));
    assert_eq!(verdict.displaced, vec![ssh_id.clone()]);
    // When it dials again it is refused, whichever came first.
    assert_eq!(
        registry.admit(&ssh_id, "same").admission,
        Admission::Hold(Held::SameEngine)
    );
    let verdict = registry.admit(&MachineId::local(), "same");
    assert_eq!(verdict.displaced.len(), 2);
    assert!(verdict.displaced.contains(&paired_id) && verdict.displaced.contains(&ssh_id));
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn of_two_ssh_routes_to_one_engine_the_later_is_closed_until_the_first_is_removed() {
    let directory = scratch("registry-two");
    let (first, second) = (ssh("a", "a-box"), ssh("b", "b-box"));
    let (first_id, second_id) = (first.id.clone(), second.id.clone());
    let mut registry = Registry::new(directory.clone(), vec![first, second]);
    assert!(admitted(&registry.admit(&first_id, "same")));
    assert_eq!(
        registry.admit(&second_id, "same").admission,
        Admission::Hold(Held::SameEngine)
    );
    registry.remove(&first_id);
    assert!(admitted(&registry.admit(&second_id, "same")));
    assert_eq!(Saved::load(&directory).len(), 1);
    std::fs::remove_dir_all(directory).unwrap();
}
