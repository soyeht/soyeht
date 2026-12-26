//! Taking this computer off the machines it paired with, before the app is uninstalled with its
//! data (contract 13, section 7).

use super::{Route, Saved, revoke};
use soyeht_platform::log;
use std::{
    collections::HashSet,
    path::Path,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

/// Asks every paired machine saved in `directory`, all at once and for no longer than `within` in
/// all, to revoke this computer's device, as removing a machine asks. One that did is taken off
/// the saved list; one that did not answer stays on it, and `soyeht uninstall` names it as still
/// listing this computer. Blocks while it waits.
pub fn leave_paired(directory: &Path, within: Duration) {
    let loaded = Saved::load(directory);
    if !loaded.intact {
        return;
    }
    let (revoked, answers) = mpsc::channel();
    for record in &loaded.machines {
        let Route::Paired { credential } = &record.route else {
            continue;
        };
        let (revoked, id, credential) = (revoked.clone(), record.id.clone(), credential.clone());
        // A machine that does not answer is left with its thread, which ends with the program.
        thread::spawn(move || {
            if revoke::own_device(None, &credential) {
                // ignored: an answer past the deadline is waited for by nobody.
                let _ = revoked.send(id);
            }
        });
    }
    drop(revoked);
    let deadline = Instant::now() + within;
    let mut gone = HashSet::new();
    while let Ok(id) = answers.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        gone.insert(id);
    }
    if gone.is_empty() {
        return;
    }
    let kept: Vec<Saved> = loaded
        .machines
        .into_iter()
        .filter(|record| !gone.contains(&record.id))
        .collect();
    if let Err(error) = Saved::store(directory, &kept, &loaded.foreign) {
        log::failure("desktop.machines_not_left", &error);
    }
}
