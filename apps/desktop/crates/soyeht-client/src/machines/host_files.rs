//! What of this computer's files, folders and web view the panes of a machine may use (contract 22,
//! section 7): a path is a path on the engine's machine, and a web pane is drawn by the app there.

use super::{MachineId, Presence};
use crate::{
    attachments::{Draft, Rejection, stage_path},
    file_links::Dialect,
};
use soyeht_protocol::client_policy;
use std::path::Path;

/// How the paths that the content of `machine` shows are written: this computer's way for its own,
/// and for another what it said of itself (`presence`). None while it has not said: nothing is then
/// read as a path by a guess.
pub fn paths_dialect(machine: &MachineId, presence: Option<&Presence>) -> Option<Dialect> {
    if *machine == MachineId::local() {
        return Some(Dialect::HOST);
    }
    presence?.dialect()
}

/// Stages a file picked, dropped or pasted on this computer for a pane of `machine`: a file that is
/// not sent as a prepared picture is linked where it is only when that engine is this computer's
/// own, else sent as its bytes, so that this computer's path never leaves it. A pane whose engine is
/// not known (`None`) is held as another machine's. It does blocking IO.
pub fn stage_file(machine: Option<&MachineId>, path: &Path) -> Result<Draft, Rejection> {
    stage_path(path, machine == Some(&MachineId::local()))
}

/// Where a folder is chosen with a machine in view (contract 22, section 7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderChooser {
    /// This computer's folder dialog: the machine in view is this computer.
    System,
    /// The list the machine's engine gives (`folder.list`), which the application draws.
    Engine,
    /// Nothing lists the machine's folders, and the application says these words instead.
    Unavailable(&'static str),
}

/// How a folder is chosen with `machine` in view, whose engine `lists_folders` or not (none while
/// it has not said): never this computer's dialog for another machine.
pub fn folder_chooser(machine: &MachineId, lists_folders: Option<bool>) -> FolderChooser {
    if *machine == MachineId::local() {
        FolderChooser::System
    } else if lists_folders == Some(false) {
        FolderChooser::Unavailable(client_policy::MACHINE_FOLDER_NOT_CHOOSABLE)
    } else {
        FolderChooser::Engine
    }
}

/// What a web pane of `machine` says in place of a page: none for this computer's, which this
/// window draws.
pub fn web_pane_refusal(machine: Option<&MachineId>) -> Option<&'static str> {
    (machine != Some(&MachineId::local())).then_some(client_policy::MACHINE_NO_WEB_PANE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Event, attachments::Source, testing::scratch};
    use soyeht_protocol::{EngineMachine, MachineSystem, limits::PROMPT_ATTACHMENT_BYTES};
    use std::fs;

    #[test]
    fn another_machines_paths_are_read_as_it_writes_them_and_not_before_it_says() {
        let remote = MachineId::new();
        let said = |system| {
            let mut presence = Presence::default();
            presence.apply(&Event::Machine(EngineMachine {
                name: "box".to_owned(),
                system,
                architecture: None,
                user: None,
            }));
            presence
        };
        for (system, dialect) in [
            (MachineSystem::Windows, Some(Dialect::Windows)),
            (MachineSystem::Linux, Some(Dialect::Posix)),
            (MachineSystem::Macos, Some(Dialect::Posix)),
            (MachineSystem::Unknown, None),
        ] {
            let presence = said(system);
            assert_eq!(paths_dialect(&remote, Some(&presence)), dialect);
        }
        // Not said yet, and not carried over to the next connection.
        assert_eq!(paths_dialect(&remote, Some(&Presence::default())), None);
        let mut again = said(MachineSystem::Windows);
        again.apply(&Event::Connected(crate::Snapshot::default()));
        assert_eq!(paths_dialect(&remote, Some(&again)), None);
        assert_eq!(
            paths_dialect(&MachineId::local(), None),
            Some(Dialect::HOST)
        );
    }

    #[test]
    fn a_file_for_another_machine_goes_as_bytes_within_the_limit_and_never_as_a_path() {
        let folder = scratch("host-files");
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("notes.txt");
        fs::write(&file, "words").unwrap();
        let large = folder.join("large.bin");
        fs::write(&large, vec![0; PROMPT_ATTACHMENT_BYTES + 1]).unwrap();
        let local = MachineId::local();
        let remote = MachineId::new();

        for path in [&file, &large] {
            let linked = stage_file(Some(&local), path).unwrap();
            assert!(matches!(linked.source, Source::HostFile(_)));
        }
        for machine in [Some(&remote), None] {
            let draft = stage_file(machine, &file).unwrap();
            assert_eq!(draft.source, Source::Bytes(b"words".to_vec()));
            assert_eq!(draft.wire().0.path, None);
            assert_eq!(
                stage_file(machine, &large),
                Err(Rejection::TooLarge {
                    name: "large.bin".to_owned()
                })
            );
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn only_this_computer_has_its_folder_dialog_and_its_web_panes() {
        let local = MachineId::local();
        let remote = MachineId::new();
        for said in [None, Some(false), Some(true)] {
            assert_eq!(folder_chooser(&local, said), FolderChooser::System);
        }
        assert_eq!(
            folder_chooser(&remote, Some(false)),
            FolderChooser::Unavailable(client_policy::MACHINE_FOLDER_NOT_CHOOSABLE)
        );
        for said in [None, Some(true)] {
            assert_eq!(folder_chooser(&remote, said), FolderChooser::Engine);
        }
        assert_eq!(web_pane_refusal(Some(&local)), None);
        for machine in [Some(&remote), None] {
            assert_eq!(
                web_pane_refusal(machine),
                Some(client_policy::MACHINE_NO_WEB_PANE)
            );
        }
    }
}
