use super::*;
use crate::testing::scratch;
use serde_json::Value;
use std::fs;

#[test]
fn two_windows_keep_each_others_drafts_and_prune_only_gone_panes() {
    let (dir, now) = (scratch("kept-two-win"), Instant::now());
    fs::create_dir_all(&dir).unwrap();
    let (mut a, mut b) = (KeptDrafts::load(dir.clone()), KeptDrafts::load(dir.clone()));
    a.sync([("p1", "from a")], now);
    a.flush();
    b.sync([("p2", "from b")], now);
    b.flush();
    a.prune(["p1"], now);
    a.sync([("p1", "from a2")], now);
    a.flush();
    let mut after = KeptDrafts::load(dir.clone());
    assert_eq!(after.take_restored("p1").as_deref(), Some("from a2"));
    assert_eq!(after.take_restored("p2").as_deref(), Some("from b"));
    a.prune(["p1", "p2"], now);
    a.prune(["p1"], now);
    a.flush();
    assert_eq!(KeptDrafts::load(dir.clone()).take_restored("p2"), None);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn non_text_entries_stay_and_unreadable_drafts_move_aside() {
    let (dir, now) = (scratch("kept-mixed"), Instant::now());
    fs::create_dir_all(&dir).unwrap();
    let (file, aside) = (dir.join(FILE), dir.join("composer-drafts.unreadable.json"));
    fs::write(&file, r#"{"p1":"keep","meta":{"v":1},"n":42}"#).unwrap();
    let mut kept = KeptDrafts::load(dir.clone());
    assert_eq!(kept.take_restored("p1").as_deref(), Some("keep"));
    kept.sync([("p1", "edited")], now);
    kept.flush();
    let saved: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(saved["p1"], "edited");
    assert_eq!((&saved["meta"]["v"], &saved["n"]), (&1.into(), &42.into()));
    fs::write(&aside, "older").unwrap();
    fs::write(&file, "{bad").unwrap();
    let mut broken = KeptDrafts::load(dir.clone());
    broken.sync([("p1", "fresh")], now);
    broken.flush();
    assert_eq!(fs::read_to_string(&aside).unwrap(), "{bad");
    let restored = KeptDrafts::load(dir.clone()).take_restored("p1");
    assert_eq!(restored.as_deref(), Some("fresh"));
    fs::remove_file(&aside).unwrap();
    fs::create_dir(&aside).unwrap();
    fs::write(&file, "{stuck").unwrap();
    let mut blocked = KeptDrafts::load(dir.clone());
    blocked.sync([("p1", "new")], now);
    blocked.flush();
    assert_eq!(fs::read_to_string(&file).unwrap(), "{stuck");
    fs::remove_dir_all(dir).unwrap();
}
