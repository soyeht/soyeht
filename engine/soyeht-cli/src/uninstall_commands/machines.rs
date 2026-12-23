//! The machines the window saved in the data directory, as a deletion of the data needs them: a
//! paired one keeps this computer in its list of devices, and a Mac keeps the access to it in the
//! Keychain. The Mac app writes the file as a list and the window of Linux and Windows under
//! `machines` (`contracts/vectors/saved-machines.json`).

use serde_json::Value;
use soyeht_protocol::{client_policy::SAVED_MACHINES_FILE, text::scrub};
use std::{fs, io, path::Path};

/// The longest name of a machine passed on and shown: the other computer chose it.
const NAME_CHARS: usize = 64;
/// The most names one run passes on and says; the others are counted. The command line that
/// carries them has a limit, and a message a person reads has a length.
pub(super) const NAMES_SAID: usize = 32;

/// A saved machine that was paired: the other computer lists this one among its devices. Its
/// name is the other computer's own word: no control or hidden characters, at most
/// [`NAME_CHARS`] characters, and `?` when nothing is left of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Paired {
    pub(super) id: String,
    pub(super) name: String,
}

/// The paired machines still saved in `data`. A window that uninstalls takes the ones that
/// revoked this computer off the list first, so what is here still lists it. No file is none.
pub(super) fn paired(data: &Path) -> io::Result<Vec<Paired>> {
    let text = match fs::read(data.join(SAVED_MACHINES_FILE)) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let document: Value = serde_json::from_slice(&text)?;
    let records = document
        .get("machines")
        .unwrap_or(&document)
        .as_array()
        .ok_or(io::ErrorKind::InvalidData)?;
    Ok(records
        .iter()
        // The window of Linux and Windows names the route; the Mac's is an object of one key.
        .filter(|record| record["route"] == "paired" || record["route"].get("paired").is_some())
        .filter_map(|record| {
            Some(Paired {
                id: record["id"].as_str()?.to_owned(),
                name: said(record["name"].as_str()?),
            })
        })
        .collect())
}

fn said(name: &str) -> String {
    let name: String = scrub(name).chars().take(NAME_CHARS).collect();
    if name.is_empty() {
        "?".to_owned()
    } else {
        name
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_paired_machines_of_both_forms_of_the_file_are_read() {
        let vectors: Value = serde_json::from_str(include_str!(
            "../../../../contracts/vectors/saved-machines.json"
        ))
        .unwrap();
        let directory = std::env::temp_dir().join(format!("sn-saved-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&directory).unwrap();
        assert_eq!(paired(&directory).unwrap(), []);
        for form in ["mac", "desktop"] {
            let text = serde_json::to_vec(&vectors[form]).unwrap();
            fs::write(directory.join(SAVED_MACHINES_FILE), text).unwrap();
            let read: Vec<[String; 2]> = paired(&directory)
                .unwrap()
                .into_iter()
                .map(|machine| [machine.id, machine.name])
                .collect();
            assert_eq!(
                serde_json::to_value(read).unwrap(),
                vectors["paired"],
                "{form}"
            );
        }
        let long = "n".repeat(NAME_CHARS + 1);
        let odd = [
            "a\nforged: ok",
            "\u{1b}]0;t\u{7}",
            "-x",
            "\u{0}\n",
            long.as_str(),
        ];
        let records: Vec<Value> = odd
            .iter()
            .map(|name| serde_json::json!({ "id": "i", "name": name, "route": "paired" }))
            .collect();
        let text = serde_json::to_vec(&records).unwrap();
        fs::write(directory.join(SAVED_MACHINES_FILE), text).unwrap();
        let read: Vec<String> = paired(&directory)
            .unwrap()
            .into_iter()
            .map(|machine| machine.name)
            .collect();
        assert_eq!(
            read,
            ["aforged: ok", "]0;t", "-x", "?", &long[..NAME_CHARS]]
        );
        fs::write(directory.join(SAVED_MACHINES_FILE), "{not json").unwrap();
        assert!(paired(&directory).is_err());
        fs::remove_dir_all(directory).unwrap();
    }
}
