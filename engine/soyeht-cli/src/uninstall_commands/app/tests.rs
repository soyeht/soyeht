use super::super::tests::{Rig, Yes};
use super::*;

/// A program in `folders` below the rig's root.
fn program(rig: &Rig, folders: &str) -> PathBuf {
    let folder = rig.root.join(folders);
    fs::create_dir_all(&folder).unwrap();
    let program = folder.join("soyeht");
    fs::write(&program, "program").unwrap();
    program
}

fn planned(rig: &Rig, commands: &Yes, executable: &Path) -> Result<Option<AppFiles>> {
    plan(&rig.layout, commands, &rig.root.join("base"), executable)
}

#[test]
fn on_a_mac_only_the_app_of_this_profile_around_the_program_is_moved_to_the_trash() {
    let mut rig = Rig::new("bundle");
    rig.layout.system = System::Macos;
    let inside = program(&rig, "Applications/Soyeht Next.app/Contents/MacOS");
    let commands = Yes {
        bundle_id: rig.layout.profile.macos_app_id.to_owned(),
        ..Yes::default()
    };
    let app = planned(&rig, &commands, &inside).unwrap().unwrap();
    let AppFiles::Bundle(bundle) = &app else {
        panic!("{app:?}");
    };
    assert!(bundle.ends_with("Applications/Soyeht Next.app"));
    app.remove(&commands).unwrap();
    assert_eq!(
        commands.asked.borrow().last().unwrap(),
        &format!("/usr/bin/trash {}", bundle.display())
    );

    // A program outside an app has no app to move.
    let loose = program(&rig, "build");
    assert!(planned(&rig, &commands, &loose).is_err());
}

#[test]
fn an_app_of_another_bundle_identifier_and_the_legacy_app_are_never_touched() {
    let mut rig = Rig::new("foreign");
    rig.layout.system = System::Macos;
    let inside = program(&rig, "Applications/Other.app/Contents/MacOS");
    for id in [
        soyeht_protocol::legacy::BUNDLE_IDS[0],
        soyeht_protocol::profile::DEV.macos_app_id,
        "com.example.editor",
        "",
    ] {
        let commands = Yes {
            bundle_id: id.to_owned(),
            ..Yes::default()
        };
        let error = planned(&rig, &commands, &inside).unwrap_err().to_string();
        assert!(error.contains("not this profile's"), "{id}: {error}");
    }
    // The legacy app is refused by its name before anything is asked about it.
    let legacy = format!(
        "Applications/{}/Contents/MacOS",
        soyeht_protocol::legacy::APPLICATIONS[0]
    );
    let inside = program(&rig, &legacy);
    let commands = Yes {
        bundle_id: rig.layout.profile.macos_app_id.to_owned(),
        ..Yes::default()
    };
    assert!(planned(&rig, &commands, &inside).is_err());
    assert!(commands.asked.borrow().is_empty());
}

#[test]
fn on_linux_the_programs_the_appimage_copied_go_and_a_packages_files_stay() {
    let mut rig = Rig::new("appimage");
    rig.layout.system = System::Linux;
    let commands = Yes::default();
    let packaged = program(&rig, "usr/lib/soyeht");
    assert_eq!(planned(&rig, &commands, &packaged).unwrap(), None);

    let copied = program(&rig, "base/soyeht-next-appimage/programs");
    let app = planned(&rig, &commands, &copied).unwrap().unwrap();
    assert!(app.remove(&commands).unwrap());
    assert!(!rig.root.join("base/soyeht-next-appimage").exists());
    assert!(packaged.is_file());
    assert!(commands.asked.borrow().is_empty());
}

#[cfg(unix)]
#[test]
fn an_appimage_folder_that_is_a_link_is_left_and_the_report_says_so() {
    let mut rig = Rig::new("linked");
    rig.layout.system = System::Linux;
    let commands = Yes::default();
    let copied = program(&rig, "elsewhere/programs");
    fs::create_dir_all(rig.root.join("base")).unwrap();
    let link = rig.root.join("base/soyeht-next-appimage");
    std::os::unix::fs::symlink(rig.root.join("elsewhere"), &link).unwrap();
    let app = planned(&rig, &commands, &copied).unwrap().unwrap();
    assert!(!app.remove(&commands).unwrap(), "nothing was removed");
    assert!(copied.is_file());
}

#[test]
fn a_windows_copy_leaves_its_files_to_its_installer() {
    let mut rig = Rig::new("windows");
    rig.layout.system = System::Windows;
    let installed = program(&rig, "Programs/Soyeht Next");
    assert_eq!(planned(&rig, &Yes::default(), &installed).unwrap(), None);
}

#[test]
fn the_folder_is_the_one_the_appimage_launcher_copies_into() {
    let launcher = include_str!("../../../../../apps/desktop/packaging/linux/AppRun");
    assert!(launcher.contains(&format!("/{APPIMAGE_FOLDER}\n")));
    assert!(launcher.contains("programs=$base/programs\n"));
}

/// A folder below `temporary` that holds what this product's AppImage unpacks.
#[cfg(unix)]
fn unpacked(temporary: &Path, name: &str) -> PathBuf {
    let folder = temporary.join(name);
    fs::create_dir_all(folder.join("usr/lib/soyeht")).unwrap();
    fs::write(folder.join(EXTRACTED_MARKER), "build").unwrap();
    folder
}

/// What the runtime left unpacked goes with an uninstall, and nothing else that is named like it.
#[cfg(unix)]
#[test]
fn a_folder_this_appimage_unpacked_and_left_is_removed_and_no_other() {
    let rig = Rig::new("extracted");
    let temporary = rig.root.join("tmp");
    let left = unpacked(&temporary, "appimage_extracted_9e60f46d");
    let named_otherwise = unpacked(&temporary, "appimage-build");
    let another = temporary.join("appimage_extracted_another");
    fs::create_dir_all(another.join("usr/lib")).unwrap();
    let elsewhere = unpacked(&rig.root, "elsewhere");
    let link = temporary.join("appimage_extracted_link");
    std::os::unix::fs::symlink(&elsewhere, &link).unwrap();

    let folders = [temporary.clone(), rig.root.join("missing")];
    assert_eq!(forget_extracted(&folders), Vec::<String>::new());
    assert!(!left.exists());
    for kept in [&named_otherwise, &another, &link, &elsewhere] {
        assert!(kept.exists(), "{}", kept.display());
    }
    let launcher = include_str!("../../../../../apps/desktop/packaging/linux/AppRun");
    assert!(launcher.contains("source_folder=$appdir/usr/lib/soyeht\n"));
    assert!(EXTRACTED_MARKER.starts_with("usr/lib/soyeht/"));
}

#[cfg(unix)]
#[test]
fn no_folder_is_removed_when_the_processes_cannot_all_be_read() {
    let rig = Rig::new("unread");
    let temporary = rig.root.join("tmp");
    let folder = unpacked(&temporary, "appimage_extracted_unread");
    let folders = [temporary];
    let unread = || Err(io::Error::other("past a bound"));
    assert_eq!(forget_unused(&folders, unread), Vec::<String>::new());
    assert!(folder.is_dir());
    assert_eq!(
        forget_unused(&folders, || Ok(Vec::new())),
        Vec::<String>::new()
    );
    assert!(!folder.exists());
}

/// A folder a process of this person uses stays while it runs: one that runs a file inside it,
/// and one that only names it, as the programs of another profile's window do.
#[cfg(target_os = "linux")]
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
