//! The client's own record of a machine (contract 22, sections 1 and 3): an id the client makes
//! when the person adds it, the route and what the route needs, the name the person sees and the
//! engine id it answered with the first time. It is the key of everything the client keeps for the
//! machine; the engine id is what the other side says and is never a key.

use super::Target;
use crate::device::Credential;
use serde::{Deserialize, Serialize};
use std::{fs, io, path::Path};

/// The file, inside the profile directory. It holds the list of engines and, for a paired one, its
/// credential, so only the account reads it (`soyeht_platform::fs`, owner only).
const FILE: &str = "machines.json";

/// The id the client gave a machine. The local engine's is [`MachineId::local`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct MachineId(String);

impl MachineId {
    /// An id for a machine the person adds.
    pub fn new() -> Self {
        Self(uuid::Uuid::new_v4().to_string())
    }

    /// The local engine, which is not in the list and cannot be removed.
    pub fn local() -> Self {
        Self("local".to_owned())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Default for MachineId {
    fn default() -> Self {
        Self::new()
    }
}

/// How the client reaches a remote engine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "route", rename_all = "camelCase")]
pub enum Route {
    /// The system's `ssh`, which runs `soyeht connect` on the machine (section 4).
    Ssh { target: Target },
    /// The engine's own socket on the tailnet, as a paired device (section 5).
    Paired { credential: Credential },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    pub id: MachineId,
    pub name: String,
    #[serde(flatten)]
    pub route: Route,
    /// The engine id the machine answered with the first time, checked at every later connection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine_id: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct Document {
    machines: Vec<serde_json::Value>,
}

impl Saved {
    pub fn new(name: &str, route: Route) -> Self {
        Self {
            id: MachineId::new(),
            name: name.to_owned(),
            route,
            engine_id: None,
        }
    }

    /// The machines `directory` holds. A missing file is a first run. A record that cannot be read
    /// (a route a later version knows) is logged and left out, so one never stops the others.
    pub fn load(directory: &Path) -> Vec<Self> {
        let text = match fs::read_to_string(directory.join(FILE)) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Vec::new(),
            Err(error) => {
                soyeht_platform::log::failure("desktop.machines_unreadable", &error);
                return Vec::new();
            }
        };
        let Ok(document) = serde_json::from_str::<Document>(&text) else {
            soyeht_platform::log::event("desktop.machines_invalid", &[]);
            return Vec::new();
        };
        document
            .machines
            .into_iter()
            .filter_map(|record| {
                let saved = serde_json::from_value(record).ok();
                if saved.is_none() {
                    soyeht_platform::log::event("desktop.machine_record_invalid", &[]);
                }
                saved
            })
            .collect()
    }

    /// Writes the list to `directory`, replacing the file in one step.
    pub fn store(directory: &Path, machines: &[Self]) -> io::Result<()> {
        fs::create_dir_all(directory)?;
        soyeht_platform::fs::set_private_dir(directory)?;
        let machines = machines
            .iter()
            .map(serde_json::to_value)
            .collect::<Result<Vec<_>, _>>()?;
        soyeht_platform::fs::write_atomic(
            &directory.join(FILE),
            &serde_json::to_vec_pretty(&Document { machines })?,
            soyeht_platform::fs::WriteMode::OwnerOnly,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::scratch;

    fn ssh(text: &str) -> Saved {
        let target = Target::parse(text).unwrap();
        Saved::new("box", Route::Ssh { target })
    }

    #[test]
    fn a_target_comes_back_as_it_was_typed_and_is_checked_again_when_read() {
        for text in ["box", "ana@box:2222", "[fe80::1%en0]:22", "ana@[::1]"] {
            let kept = serde_json::to_string(&Target::parse(text).unwrap()).unwrap();
            assert_eq!(kept, format!("\"{text}\""));
            assert_eq!(serde_json::from_str::<Target>(&kept).unwrap().text(), text);
        }
        assert!(serde_json::from_str::<Target>("\"-oProxyCommand=x@box\"").is_err());
    }

    #[test]
    fn the_list_is_kept_owner_only_and_a_record_a_later_version_wrote_is_left_out() {
        let directory = scratch("saved-list");
        let mut kept = ssh("ana@box");
        kept.engine_id = Some("e1".into());
        Saved::store(&directory, &[kept.clone(), ssh("other")]).unwrap();
        let file = directory.join(FILE);
        // A record of a route this version does not know, between two it does.
        let mut document: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        document["machines"].as_array_mut().unwrap().insert(
            1,
            serde_json::json!({"id": "x", "name": "n", "route": "carrier-pigeon"}),
        );
        fs::write(&file, document.to_string()).unwrap();
        let read = Saved::load(&directory);
        assert_eq!(read.len(), 2);
        assert_eq!(read[0], kept);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            Saved::store(&directory, &read).unwrap();
            assert_eq!(
                fs::metadata(&file).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        assert!(Saved::load(&scratch("saved-none")).is_empty());
        fs::remove_dir_all(directory).unwrap();
    }
}
