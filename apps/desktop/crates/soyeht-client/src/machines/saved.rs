//! The client's own record of a machine (contract 22, sections 1 and 3): an id the client makes
//! when the person adds it, the route and what the route needs, the name the person sees and the
//! engine id it answered with the first time. It is the key of everything the client keeps for the
//! machine; the engine id is what the other side says and is never a key.

use super::Target;
use crate::device::Credential;
use serde::{Deserialize, Serialize};
use soyeht_platform::fs::FileLock;
use std::{
    fs, io,
    path::Path,
    sync::{Mutex, PoisonError},
    thread,
    time::{Duration, Instant},
};

/// The file, inside the profile directory. It holds the list of engines and, for a paired one, its
/// credential, so only the account reads it (`soyeht_platform::fs`, owner only).
const FILE: &str = soyeht_protocol::client_policy::SAVED_MACHINES_FILE;
const LOCK_WAIT: Duration = Duration::from_secs(2);
const LOCK_POLL: Duration = Duration::from_millis(10);

static EDIT_MUTEX: Mutex<()> = Mutex::new(());

fn acquire_lock(path: &Path) -> io::Result<fs::File> {
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)?;
    let deadline = Instant::now() + LOCK_WAIT;
    loop {
        match soyeht_platform::fs::try_lock_file(&file)? {
            FileLock::Taken | FileLock::Unsupported => return Ok(file),
            FileLock::Held => {
                if Instant::now() >= deadline {
                    return Err(io::Error::new(
                        io::ErrorKind::WouldBlock,
                        "machines list lock held",
                    ));
                }
                thread::sleep(LOCK_POLL);
            }
        }
    }
}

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
#[serde(rename_all = "camelCase")]
pub struct Saved {
    pub id: MachineId,
    pub name: String,
    #[serde(flatten)]
    pub route: Route,
    /// The engine id the machine answered with the first time, checked at every later connection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine_id: Option<String>,
}

/// What the file held.
pub struct Loaded {
    pub machines: Vec<Saved>,
    /// Records this version cannot read, which it writes back as they were.
    pub foreign: Vec<serde_json::Value>,
    /// False when the file exists and could not be read: it is not written over.
    pub intact: bool,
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

    /// What `directory` holds. A missing file is a first run. A record that cannot be read (a route
    /// a later version knows) is logged and kept as it is, to be written back, so one never hides
    /// the others or is lost with them. A file that cannot be read at all is not intact, and
    /// nothing is written over it.
    pub fn load(directory: &Path) -> Loaded {
        Self::read_existing(directory).unwrap_or(Loaded {
            machines: Vec::new(),
            foreign: Vec::new(),
            intact: true,
        })
    }

    fn read_existing(directory: &Path) -> Option<Loaded> {
        let mut loaded = Loaded {
            machines: Vec::new(),
            foreign: Vec::new(),
            intact: true,
        };
        let text = match fs::read_to_string(directory.join(FILE)) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return None,
            Err(error) => {
                soyeht_platform::log::failure("desktop.machines_unreadable", &error);
                loaded.intact = false;
                return Some(loaded);
            }
        };
        let Ok(document) = serde_json::from_str::<Document>(&text) else {
            soyeht_platform::log::event("desktop.machines_invalid", &[]);
            loaded.intact = false;
            return Some(loaded);
        };
        for record in document.machines {
            if let Ok(saved) = serde_json::from_value(record.clone()) {
                loaded.machines.push(saved);
            } else {
                soyeht_platform::log::event("desktop.machine_record_invalid", &[]);
                loaded.foreign.push(record);
            }
        }
        Some(loaded)
    }

    /// Locks the list file, reads what is on disk, applies `change` and writes atomically. Never
    /// overwrites a file that could not be read.
    pub(super) fn edit(
        directory: &Path,
        fallback: Option<(&[Self], &[serde_json::Value])>,
        change: impl FnOnce(&mut Vec<Self>),
    ) -> io::Result<()> {
        let _guard = EDIT_MUTEX.lock().unwrap_or_else(PoisonError::into_inner);
        fs::create_dir_all(directory)?;
        soyeht_platform::fs::set_private_dir(directory)?;
        let _lock = acquire_lock(&directory.join(format!("{FILE}.lock")))?;
        let mut loaded = match Self::read_existing(directory) {
            Some(loaded) if !loaded.intact => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "machines list could not be read",
                ));
            }
            Some(loaded) => loaded,
            None => match fallback {
                Some((machines, foreign)) => Loaded {
                    machines: machines.to_vec(),
                    foreign: foreign.to_vec(),
                    intact: true,
                },
                None => Loaded {
                    machines: Vec::new(),
                    foreign: Vec::new(),
                    intact: true,
                },
            },
        };
        change(&mut loaded.machines);
        Self::store(directory, &loaded.machines, &loaded.foreign)
    }

    /// Writes the list to `directory`, replacing the file in one step.
    pub fn store(
        directory: &Path,
        machines: &[Self],
        foreign: &[serde_json::Value],
    ) -> io::Result<()> {
        fs::create_dir_all(directory)?;
        soyeht_platform::fs::set_private_dir(directory)?;
        let machines = machines
            .iter()
            .map(serde_json::to_value)
            .chain(foreign.iter().cloned().map(Ok))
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
    fn the_list_is_kept_owner_only_with_camel_case_keys_and_a_record_a_later_version_wrote_is_kept()
    {
        let directory = scratch("saved-list");
        let mut kept = ssh("ana@box");
        kept.engine_id = Some("e1".into());
        Saved::store(&directory, &[kept.clone(), ssh("other")], &[]).unwrap();
        let file = directory.join(FILE);
        assert!(fs::read_to_string(&file).unwrap().contains("\"engineId\""));
        // A record of a route this version does not know, between two it does.
        let unknown = serde_json::json!({"id": "x", "name": "n", "route": "carrier-pigeon"});
        let mut document: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        document["machines"]
            .as_array_mut()
            .unwrap()
            .insert(1, unknown.clone());
        fs::write(&file, document.to_string()).unwrap();
        let read = Saved::load(&directory);
        assert!(read.intact);
        assert_eq!(read.machines.len(), 2);
        assert_eq!(read.machines[0], kept);
        assert_eq!(read.foreign, vec![unknown.clone()]);
        // Written again, the record is still there.
        Saved::store(&directory, &read.machines, &read.foreign).unwrap();
        assert!(
            fs::read_to_string(&file)
                .unwrap()
                .contains("carrier-pigeon")
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            assert_eq!(
                fs::metadata(&file).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        let none = Saved::load(&scratch("saved-none"));
        assert!(none.intact && none.machines.is_empty());
        fs::write(&file, "{not json").unwrap();
        assert!(!Saved::load(&directory).intact);
        fs::remove_dir_all(directory).unwrap();
    }
}
