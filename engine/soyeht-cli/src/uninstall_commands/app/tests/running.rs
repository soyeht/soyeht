//! What a running program keeps of the folders the AppImage unpacked. Linux only: only there
//! does the run read the processes.
#![cfg(target_os = "linux")]

use super::*;

/// A folder a process of this person uses stays while it runs: one that runs a file inside it,
/// and one that only names it, as the programs of another profile's window do.
#[test]
fn a_folder_a_running_process_uses_stays_until_it_ends() {
    use std::process::{Child, Command, Stdio};

    // Waits until its input closes. A program just copied can be "busy" for a moment.
    fn waiting(mut command: Command) -> Child {
        command.args(["-c", "read line"]).stdin(Stdio::piped());
        loop {
            match command.spawn() {
                Ok(child) => return child,
                Err(error) if error.kind() == io::ErrorKind::ExecutableFileBusy => {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                Err(error) => panic!("{error}"),
            }
        }
    }

    let rig = Rig::new("in-use");
    let temporary = rig.root.join("tmp");
    let run_from = unpacked(&temporary, "appimage_extracted_run_from");
    let named = unpacked(&temporary, "appimage_extracted_named");
    let program = run_from.join("sh");
    fs::copy("/bin/sh", &program).unwrap();
    let mut naming = Command::new("/bin/sh");
    naming.env(EXTRACTED_VARIABLE, &named);
    let mut children = [waiting(Command::new(&program)), waiting(naming)];

    let folders = [temporary];
    assert_eq!(forget_extracted(&folders), Vec::<String>::new());
    assert!(run_from.exists() && named.exists());
    for child in &mut children {
        drop(child.stdin.take());
        child.wait().unwrap();
    }
    assert_eq!(forget_extracted(&folders), Vec::<String>::new());
    assert!(!run_from.exists() && !named.exists());
}
