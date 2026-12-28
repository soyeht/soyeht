use super::*;
use crate::testing::scratch;

#[test]
fn unexpected_field_keeps_other_choices_and_unknown_fields_survive() {
    let dir = scratch("prefs-per-field");
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join(FILE);
    let raw = r#"{"theme":42,"check_for_updates":false,"future":{"keep":true}}"#;
    fs::write(&file, raw).unwrap();
    let (loaded, readable) = LocalPreferences::load_checked(&dir);
    assert!(readable && loaded.theme.is_none() && !loaded.checks_for_updates());
    LocalPreferences::change(&dir, |s| s.login_start_declined = Some(true)).unwrap();
    let written: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(written["check_for_updates"], false);
    assert_eq!(written["login_start_declined"], true);
    assert_eq!(written["future"]["keep"], true);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn unreadable_preferences_move_aside_and_failed_rename_writes_nothing() {
    let dir = scratch("prefs-unreadable");
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join(FILE);
    let aside = dir.join("client-preferences.unreadable.json");
    fs::write(&aside, "older").unwrap();
    fs::write(&file, "{not json").unwrap();
    assert!(!LocalPreferences::load_checked(&dir).1);
    LocalPreferences::change(&dir, |s| s.theme = Some("neoMilk".into())).unwrap();
    assert_eq!(fs::read_to_string(&aside).unwrap(), "{not json");
    assert_eq!(LocalPreferences::load(&dir).theme, Some("neoMilk".into()));
    fs::remove_file(&aside).unwrap();
    fs::create_dir(&aside).unwrap();
    fs::write(&file, "{blocked").unwrap();
    let failed = LocalPreferences::change(&dir, |s| s.theme = Some("neoDark".into()));
    assert!(failed.is_err());
    assert_eq!(fs::read_to_string(&file).unwrap(), "{blocked");
    fs::remove_dir_all(dir).unwrap();
}
