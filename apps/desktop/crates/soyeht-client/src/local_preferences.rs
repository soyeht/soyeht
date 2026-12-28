//! What this device keeps for itself, apart from the engine's settings: the choices that differ
//! from one machine to the next, as the Mac keeps its theme in its own user defaults. They live
//! in one small file beside the engine's socket, in the profile directory.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::{
    ffi::OsStr,
    fs, io,
    path::{Path, PathBuf},
};

/// Result of reading a JSON object file from disk.
pub(crate) enum JsonObject {
    Missing,
    Found(Map<String, Value>),
    Invalid(Option<serde_json::error::Category>),
    Unreadable(io::Error),
}

/// Reads a JSON object from `path`; non-object JSON counts as `Invalid(None)`.
pub(crate) fn read_json_object(path: &Path) -> JsonObject {
    match fs::read_to_string(path) {
        Ok(text) => match serde_json::from_str::<Value>(&text) {
            Ok(Value::Object(map)) => JsonObject::Found(map),
            Ok(_) => JsonObject::Invalid(None),
            Err(error) => JsonObject::Invalid(Some(error.classify())),
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound => JsonObject::Missing,
        Err(error) => JsonObject::Unreadable(error),
    }
}

/// What the file at `path` holds, for a writer that changes only its own entries. A file that
/// cannot be read is renamed beside itself first; when that fails nothing may be written.
pub(crate) fn object_to_change(path: &Path) -> io::Result<Map<String, Value>> {
    match read_json_object(path) {
        JsonObject::Found(map) => Ok(map),
        JsonObject::Missing => Ok(Map::new()),
        JsonObject::Invalid(_) | JsonObject::Unreadable(_) => {
            set_aside_unreadable(path)?;
            Ok(Map::new())
        }
    }
}

/// Renames an unreadable file beside itself with `.unreadable` before its extension.
fn set_aside_unreadable(path: &Path) -> io::Result<()> {
    match fs::metadata(path) {
        Ok(meta) if !meta.is_file() => return Err(io::Error::other("not a regular file")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
        Ok(_) => {}
    }
    let aside = unreadable_path(path);
    match fs::rename(path, &aside) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => {
            if aside.exists() {
                fs::remove_file(&aside)?;
                fs::rename(path, &aside)
            } else {
                Err(error)
            }
        }
    }
}

fn unreadable_path(path: &Path) -> PathBuf {
    let mut name = path
        .file_stem()
        .map(OsStr::to_os_string)
        .unwrap_or_default();
    name.push(".unreadable");
    if let Some(ext) = path.extension() {
        name.push(".");
        name.push(ext);
    }
    path.with_file_name(name)
}

/// The file, inside the profile directory.
const FILE: &str = "client-preferences.json";

/// The device's own choices. A name the file does not carry is not chosen.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalPreferences {
    /// The theme the person picked, by the name the Mac persists (`neoDeepForest`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    /// Whether the window asks, at start and then daily, if a newer Soyeht is published (ADR
    /// 0122). On unless the person turned it off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check_for_updates: Option<bool>,
    /// The highest sequence number of an update manifest this device has read: an older manifest
    /// is refused (ADR 0122).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_sequence: Option<u64>,
    /// Whether the person said "Not now" to the question about keeping Soyeht running at login
    /// (ADR 0136). The window asks once; the setting in Preferences stays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub login_start_declined: Option<bool>,
    /// The workspaces whose avatar reads its replies aloud while the person types.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub read_aloud: Vec<String>,
}

/// The directory the file lives in: the one `socket` is in, so a disposable engine
/// (`SOYEHT_ENGINE_SOCKET`) keeps its own choices too.
pub fn directory(socket: &Path) -> PathBuf {
    socket.parent().map(Path::to_path_buf).unwrap_or_default()
}

impl LocalPreferences {
    /// Whether the window checks for a newer version: it does until the person says it should not.
    pub fn checks_for_updates(&self) -> bool {
        self.check_for_updates.unwrap_or(true)
    }

    /// Whether the person declined the first-run question and has not turned the setting on
    /// since.
    pub fn declined_login_start(&self) -> bool {
        self.login_start_declined.unwrap_or(false)
    }

    /// Whether the avatar of `workspace_id` reads its replies aloud.
    pub fn reads_aloud(&self, workspace_id: &str) -> bool {
        self.read_aloud.iter().any(|id| id == workspace_id)
    }

    /// Sets whether the avatar of `workspace_id` reads its replies aloud.
    pub fn set_reads_aloud(&mut self, workspace_id: &str, on: bool) {
        self.read_aloud.retain(|id| id != workspace_id);
        if on {
            self.read_aloud.push(workspace_id.to_owned());
        }
    }

    /// What `directory` holds, and whether the file was missing or readable as a JSON object.
    pub fn load_checked(directory: &Path) -> (Self, bool) {
        match read_json_object(&directory.join(FILE)) {
            JsonObject::Found(map) => (Self::from_map(&map), true),
            JsonObject::Missing => (Self::default(), true),
            JsonObject::Invalid(_) => {
                soyeht_platform::log::event("desktop.local_preferences_invalid", &[]);
                (Self::default(), false)
            }
            JsonObject::Unreadable(error) => {
                soyeht_platform::log::failure("desktop.local_preferences_unreadable", &error);
                (Self::default(), false)
            }
        }
    }

    /// What `directory` holds. A missing file is a first run; a file that cannot be read or
    /// parsed counts as empty and is logged, so a damaged file never stops the window opening.
    pub fn load(directory: &Path) -> Self {
        Self::load_checked(directory).0
    }

    fn from_map(map: &Map<String, Value>) -> Self {
        let read_aloud = map
            .get("read_aloud")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        Self {
            theme: map.get("theme").and_then(Value::as_str).map(str::to_owned),
            check_for_updates: map.get("check_for_updates").and_then(Value::as_bool),
            update_sequence: map.get("update_sequence").and_then(Value::as_u64),
            login_start_declined: map.get("login_start_declined").and_then(Value::as_bool),
            read_aloud,
        }
    }

    /// The sequence number to refuse manifests below; 0 before any was read.
    pub fn update_floor(&self) -> u64 {
        self.update_sequence.unwrap_or(0)
    }

    /// Reads the file, lets `edit` change one choice and writes the file again, so the other
    /// choices stay as they were.
    pub fn change(directory: &Path, edit: impl FnOnce(&mut Self)) -> io::Result<()> {
        let mut saved = Self::load(directory);
        edit(&mut saved);
        saved.save(directory)
    }

    /// Writes the choices to `directory`, replacing the file in one step so a crash leaves
    /// either the old file or the new one.
    pub fn save(&self, directory: &Path) -> io::Result<()> {
        let path = directory.join(FILE);
        let mut object = object_to_change(&path)?;
        self.write_into(&mut object);
        fs::create_dir_all(directory)?;
        // An owner-only write needs an owner-only directory (Windows files take its access list).
        soyeht_platform::fs::set_private_dir(directory)?;
        soyeht_platform::fs::write_atomic(
            &path,
            &serde_json::to_vec_pretty(&object)?,
            soyeht_platform::fs::WriteMode::OwnerOnly,
        )
    }

    fn write_into(&self, object: &mut Map<String, Value>) {
        set_or_remove(object, "theme", self.theme.clone().map(Value::String));
        set_or_remove(
            object,
            "check_for_updates",
            self.check_for_updates.map(Value::Bool),
        );
        set_or_remove(
            object,
            "update_sequence",
            self.update_sequence.map(Value::from),
        );
        set_or_remove(
            object,
            "login_start_declined",
            self.login_start_declined.map(Value::Bool),
        );
        let aloud = (!self.read_aloud.is_empty())
            .then(|| Value::Array(self.read_aloud.iter().cloned().map(Value::String).collect()));
        set_or_remove(object, "read_aloud", aloud);
    }
}

fn set_or_remove(object: &mut Map<String, Value>, key: &str, value: Option<Value>) {
    match value {
        Some(value) => {
            object.insert(key.to_owned(), value);
        }
        None => {
            object.remove(key);
        }
    }
}

#[cfg(test)]
mod restore_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("soyeht-local-prefs-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        path
    }

    #[test]
    fn a_saved_choice_comes_back_and_the_directory_is_made_on_the_way() {
        let directory = scratch("roundtrip").join("nested");
        let chosen = LocalPreferences {
            theme: Some("neoDeepForest".into()),
            ..LocalPreferences::default()
        };
        chosen.save(&directory).unwrap();
        assert_eq!(LocalPreferences::load(&directory), chosen);
        let replaced = LocalPreferences::default();
        replaced.save(&directory).unwrap();
        assert_eq!(LocalPreferences::load(&directory), replaced);
        let _ = fs::remove_dir_all(directory.parent().unwrap());
    }

    #[test]
    fn reading_aloud_is_kept_for_each_workspace_apart() {
        let mut saved = LocalPreferences::default();
        saved.set_reads_aloud("w1", true);
        saved.set_reads_aloud("w1", true);
        saved.set_reads_aloud("w2", true);
        saved.set_reads_aloud("w2", false);
        let directory = scratch("read-aloud");
        saved.save(&directory).unwrap();
        let loaded = LocalPreferences::load(&directory);
        assert!(loaded.reads_aloud("w1") && !loaded.reads_aloud("w2"));
        assert_eq!(loaded.read_aloud.len(), 1);
        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn the_update_check_is_on_until_it_is_turned_off_and_the_choice_stays() {
        let directory = scratch("updates");
        assert!(LocalPreferences::load(&directory).checks_for_updates());
        let saved = LocalPreferences {
            check_for_updates: Some(false),
            update_sequence: Some(1_793_000_000),
            ..LocalPreferences::default()
        };
        saved.save(&directory).unwrap();
        let loaded = LocalPreferences::load(&directory);
        assert!(!loaded.checks_for_updates());
        assert_eq!(loaded, saved);
        assert_eq!(loaded.update_floor(), 1_793_000_000);
        assert_eq!(LocalPreferences::default().update_floor(), 0);
        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn declining_the_login_question_is_kept_with_the_other_choices_and_can_be_undone() {
        let directory = scratch("login");
        assert!(!LocalPreferences::load(&directory).declined_login_start());
        LocalPreferences::change(&directory, |saved| saved.theme = Some("neoMilk".into())).unwrap();
        LocalPreferences::change(&directory, |saved| saved.login_start_declined = Some(true))
            .unwrap();
        let loaded = LocalPreferences::load(&directory);
        assert!(loaded.declined_login_start());
        assert_eq!(loaded.theme.as_deref(), Some("neoMilk"));
        LocalPreferences::change(&directory, |saved| saved.login_start_declined = None).unwrap();
        assert!(!LocalPreferences::load(&directory).declined_login_start());
        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_file_that_carries_a_name_no_longer_kept_still_loads() {
        let directory = scratch("older");
        fs::create_dir_all(&directory).unwrap();
        fs::write(
            directory.join(FILE),
            r#"{"theme":"neoMilk","dismissed_notices":["softwareRenderer"]}"#,
        )
        .unwrap();
        let loaded = LocalPreferences::load(&directory);
        assert_eq!(loaded.theme.as_deref(), Some("neoMilk"));
        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn the_choices_are_kept_beside_the_socket() {
        assert_eq!(
            directory(Path::new("/run/soyeht/engine.sock")),
            PathBuf::from("/run/soyeht")
        );
    }

    #[test]
    fn a_first_run_and_a_damaged_file_both_start_empty() {
        let directory = scratch("empty");
        assert_eq!(
            LocalPreferences::load(&directory),
            LocalPreferences::default()
        );
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join(FILE), "{ not json").unwrap();
        assert_eq!(
            LocalPreferences::load(&directory),
            LocalPreferences::default()
        );
        let _ = fs::remove_dir_all(&directory);
    }
}
