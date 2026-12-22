//! What a click on something a pane shows may do on this computer (contract 22, section 7). The
//! pane of this computer's engine is as it always was; what another machine's pane shows points at
//! that machine.

use super::{MachineId, remote_own_address};
use crate::file_links::{self, Opening, Reference};
use std::path::Path;

/// Why a click on `address`, shown by a pane of `machine`, opens nothing here: none when this
/// computer's browser may have it.
pub fn address_refusal(machine: &MachineId, address: &str) -> Option<&'static str> {
    if *machine == MachineId::local() {
        None
    } else {
        remote_own_address(address)
    }
}

/// What a click on `reference`, shown by a pane of `machine` whose workspace is at `root`, opens in
/// the editor. The root and the reference are paths of that machine, so only this computer's own is
/// looked up on this computer's disk; another machine's goes to its engine as written. It does
/// blocking IO for this computer, so it is not for the interface's own thread.
pub fn file_opening(machine: &MachineId, root: &Path, reference: &Reference) -> Option<Opening> {
    if *machine == MachineId::local() {
        file_links::resolve(root, reference)
    } else {
        file_links::as_written(reference)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        device::Credential,
        machines::{Route, Saved, Target},
        testing::scratch,
    };
    use soyeht_protocol::client_policy::{MACHINE_LINK_NOT_OPENED, MACHINE_LOCAL_ADDRESS};
    use std::fs;

    /// This computer, a machine reached by `ssh` and a paired one, by the ids they are kept under.
    fn three_machines() -> [MachineId; 3] {
        let target = Target::parse("ana@box").unwrap();
        let credential = Credential::from_json(
            r#"{"engine_id":"other","device_id":"d","address":"127.0.0.1:9","token":"t",
                "key":"k","engine_key":null}"#,
        )
        .unwrap();
        [
            MachineId::local(),
            Saved::new("server", Route::Ssh { target }).id,
            Saved::new("desk", Route::Paired { credential }).id,
        ]
    }

    #[test]
    fn only_another_machines_pane_is_held_to_the_rule_of_its_own_addresses() {
        let [local, ssh, paired] = three_machines();
        let cases = [
            ("https://example.com/", None),
            ("mailto:someone@example.com", None),
            ("http://localhost:3000/", Some(MACHINE_LOCAL_ADDRESS)),
            ("http://127.1/", Some(MACHINE_LOCAL_ADDRESS)),
            ("file:///etc/hosts", Some(MACHINE_LINK_NOT_OPENED)),
            ("vscode://file/x", Some(MACHINE_LINK_NOT_OPENED)),
        ];
        for (address, refusal) in cases {
            assert_eq!(address_refusal(&local, address), None, "{address}");
            assert_eq!(address_refusal(&ssh, address), refusal, "{address}");
            assert_eq!(address_refusal(&paired, address), refusal, "{address}");
        }
    }

    #[test]
    fn a_file_of_another_machine_is_never_looked_up_on_this_disk() {
        let root = scratch("pane-links");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("here.rs"), "x").unwrap();
        let at = |path: &str| Reference {
            path: path.to_owned(),
            line: 2,
            column: None,
        };
        let opening = |path: &str| {
            Some(Opening {
                path: path.to_owned(),
                line: 2,
                column: None,
            })
        };
        let [local, ssh, paired] = three_machines();
        assert_eq!(
            file_opening(&local, &root, &at("here.rs")),
            opening("here.rs")
        );
        assert_eq!(file_opening(&local, &root, &at("not-here.rs")), None);
        for remote in [&ssh, &paired] {
            assert_eq!(
                file_opening(remote, &root, &at("not-here.rs")),
                opening("not-here.rs")
            );
            // A path that is not from the workspace's folder is nothing to ask for.
            for outside in ["/etc/passwd", "C:/x/a.rs", "//server/share/a.rs", "../a.rs"] {
                assert_eq!(file_opening(remote, &root, &at(outside)), None, "{outside}");
            }
        }
        fs::remove_dir_all(root).unwrap();
    }
}
