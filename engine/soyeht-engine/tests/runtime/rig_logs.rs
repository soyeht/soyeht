//! The rig of these tests: what is left to read when one of them fails.

use super::*;

#[test]
fn the_engine_log_outlives_the_rig_of_a_test_that_fails_and_of_no_other() {
    let rig = Rig::new();
    let kept = kept_logs(&rig.path);
    drop(rig);
    assert!(!kept.exists(), "a rig that ended well left its log");

    let mut left = None;
    let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let rig = Rig::new();
        // The engine writes its log beside its work, so its first line can be a moment away.
        wait_until("the engine writes its log", || {
            fs::metadata(rig.path.join("engine.log")).is_ok_and(|log| log.len() > 0)
        });
        fs::write(rig.path.join("engine.log.1"), "older\n").unwrap();
        left = Some((rig.path.clone(), kept_logs(&rig.path)));
        panic!("the failure this test is about");
    }));
    assert!(failed.is_err());
    let (rig, kept) = left.unwrap();
    assert!(!rig.exists());
    let log = fs::read_to_string(kept.join("engine.log")).unwrap();
    assert!(log.contains("\"event\":"), "{log}");
    assert_eq!(
        fs::read_to_string(kept.join("engine.log.1")).unwrap(),
        "older\n"
    );
    fs::remove_dir_all(kept).unwrap();
}
