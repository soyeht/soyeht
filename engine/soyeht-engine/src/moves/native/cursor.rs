//! Cursor's session files (contract 26, section 6.2). The agent started with `acp` keeps each
//! session in one folder, `~/.cursor/acp-sessions/<session id>/`: `meta.json` (its schema
//! version, the folder it ran in and its title), and `store.db`, an SQLite database, with the
//! write-ahead log that holds what it has not folded in yet. The `-shm` file is an index that
//! SQLite builds again from the log, so it is not carried.
//!
//! Permission grants ("always allow this command") live in `cli-config.json`, outside the
//! session's folder, so no file here holds them.

use super::layout::{Layout, SessionFile, same_version};
use std::path::Path;

/// The program the adapter is named after, as the catalogue lists it.
pub(super) const HARNESS: &str = "registry.cursor";

pub(super) const FILES: &[SessionFile] = &[
    SessionFile {
        name: "meta.json",
        required: true,
        grants: false,
    },
    SessionFile {
        name: "store.db",
        required: true,
        grants: false,
    },
    SessionFile {
        name: "store.db-wal",
        required: false,
        grants: false,
    },
];

/// The layout of the sessions under the harness's own folder, `~/.cursor`.
pub(super) fn layout(home: &Path) -> Layout {
    Layout {
        name: "cursor",
        sessions: home.join(".cursor").join("acp-sessions"),
        files: FILES,
        rewrite: Some(rewrite),
        accepts: same_version,
    }
}

/// `meta.json` names the folder the session ran in, and the harness checks it when it loads the
/// session; the other files are the database, which holds the conversation and is left as it is.
fn rewrite(name: &str, bytes: &[u8], cwd: &str) -> Option<Vec<u8>> {
    if name != "meta.json" {
        return Some(bytes.to_vec());
    }
    let mut meta: serde_json::Map<String, serde_json::Value> =
        serde_json::from_slice(bytes).ok()?;
    meta.insert("cwd".into(), cwd.into());
    serde_json::to_vec(&meta).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folder_of_a_session_is_under_the_harnesss_own_and_the_names_are_the_three_it_keeps() {
        let layout = layout(Path::new("/home/a"));
        assert_eq!(
            layout.folder_of("0f8fad5b"),
            Path::new("/home/a/.cursor/acp-sessions/0f8fad5b")
        );
        let names: Vec<&str> = layout.files.iter().map(|file| file.name).collect();
        assert_eq!(names, ["meta.json", "store.db", "store.db-wal"]);
        assert!(layout.can_carry() && layout.files.iter().all(|file| !file.grants));
    }

    #[test]
    fn meta_names_the_folder_it_runs_in_now_and_the_database_is_left_alone() {
        let meta = br#"{"schemaVersion":1,"cwd":"/old/place","title":"T"}"#;
        let fixed = rewrite("meta.json", meta, "/new/place").unwrap();
        let fixed: serde_json::Value = serde_json::from_slice(&fixed).unwrap();
        assert_eq!(fixed["cwd"], "/new/place");
        assert_eq!(
            (&fixed["title"], &fixed["schemaVersion"]),
            (&"T".into(), &1.into())
        );
        assert_eq!(
            rewrite("store.db", b"\x00sqlite", "/x").unwrap(),
            b"\x00sqlite"
        );
        assert!(rewrite("meta.json", b"not json", "/x").is_none());
    }
}
