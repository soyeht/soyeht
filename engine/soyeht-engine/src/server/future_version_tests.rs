use super::*;
use soyeht_platform::fs::{file_is_owner_only, lock_singleton};
use soyeht_store::{database::Store, test_support::DatabaseProbe};
use std::time::Duration;

/// A new folder for an engine that listens. Its name is short: a socket path holds 104 bytes on
/// macOS, whose temporary folder alone takes 49.
pub(super) fn socket_directory() -> PathBuf {
    std::env::temp_dir().join(format!("sn-{}", uuid::Uuid::new_v4().simple()))
}

fn config_for(directory: PathBuf) -> Config {
    Config {
        directory,
        profile: &soyeht_protocol::profile::DEV,
        listen: vec![SocketAddr::from(([127, 0, 0, 1], 0))],
        tailnet_port: None,
        supervisor_program: None,
        hooks: Arc::new(crate::hooks::NoHooks),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn future_version_writes_note_under_engine_lock_and_open_removes_it() {
    let directory = socket_directory();
    drop(Store::open(&directory).unwrap());
    let probe = DatabaseProbe::open(&directory).unwrap();
    let future = probe.raise_schema().unwrap();
    drop(probe);
    let note = directory.join(DATA_IS_NEWER);

    // An engine that cannot take `engine.lock` must not write the note.
    let held = lock_singleton(&directory, ENGINE_LOCK).unwrap();
    let busy = run(config_for(directory.clone())).await.unwrap_err();
    assert!(matches!(busy, Error::AlreadyRunning));
    assert!(!note.exists());
    drop(held);

    let refused = run(config_for(directory.clone())).await.unwrap_err();
    assert!(matches!(
        refused,
        Error::Storage(soyeht_store::Error::FutureVersion(version)) if version == future
    ));
    assert!(note.is_file());
    assert!(file_is_owner_only(&File::open(&note).unwrap()).unwrap());

    // Once a compatible database is in place, an engine that opens it removes the note.
    for name in ["soyeht.db", "soyeht.db-wal", "soyeht.db-shm"] {
        // ignored: WAL sidecars may not exist after a clean close.
        let _ = fs::remove_file(directory.join(name));
    }
    let server = tokio::spawn(run(config_for(directory.clone())));
    let socket = directory.join(ENGINE_SOCKET);
    tokio::time::timeout(Duration::from_secs(10), async {
        while soyeht_platform::local::connect(&socket).is_err() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    assert!(!note.exists());
    server.abort();
    // ignored: the server task was aborted once the note was verified gone.
    let _ = server.await;
    // ignored: background tasks may still hold files briefly on Windows.
    let _ = fs::remove_dir_all(directory);
}
