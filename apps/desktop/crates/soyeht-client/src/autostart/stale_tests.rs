use super::{
    tests::{Fake, Lock, ensured_without_starting, plan},
    *,
};

fn stale() -> Fake {
    let mut host = Fake::new();
    host.stale = true;
    host
}

#[test]
fn a_stale_registration_is_repaired_under_the_lock_instead_of_starting_the_old_service() {
    let mut host = stale();
    host.engine_after_service = true;
    host.missing = vec!["soyeht-engine", "soyeht-ptyd"];
    ensured_without_starting(&host);
    assert_eq!(host.repair_asked.get(), 1);
    assert_eq!(host.service_asked.get(), 0);
}

#[test]
fn a_stale_repair_that_fails_falls_back_to_the_windows_own_programs() {
    let mut host = stale();
    host.repair_fails = true;
    host.engine_after = Some(3);
    assert_eq!(ensure(&plan(), &host), Ok(()));
    assert_eq!(host.repair_asked.get(), 1);
    assert_eq!(host.service_asked.get(), 0);
    assert_eq!(host.started(), ["soyeht-ptyd", "soyeht-engine"]);
}

#[test]
fn a_window_that_loses_the_lock_does_not_repair_a_stale_registration() {
    let mut host = stale();
    host.lock = Lock::Held;
    host.engine_after = Some(2);
    ensured_without_starting(&host);
    assert_eq!(host.repair_asked.get(), 0);
    assert_eq!(host.service_asked.get(), 0);
}
