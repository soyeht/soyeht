use super::*;
use crate::{
    test_panes,
    test_paths::{Folder, scratch_folder},
};
use serde_json::json;
use soyeht_protocol::{Actor, EngineCapability, ErrorKind, Role, method};

/// A home with two folders, a hidden one and a file. A scratch one, as every test of this method
/// must use: macOS asks the person before it lets a program read the account's own folders.
fn home() -> Folder {
    let home = scratch_folder("folder-list");
    for folder in ["Work", "api", ".cache", "Work/inner"] {
        fs::create_dir_all(home.join(folder)).unwrap();
    }
    fs::write(home.join("notes.txt"), "words").unwrap();
    home
}

fn asked(path: Option<&Path>, name: Option<&str>) -> FolderListParams {
    FolderListParams {
        path: path.map(|path| path.to_str().unwrap().to_owned()),
        name: name.map(str::to_owned),
    }
}

fn listed(request: &FolderListParams, home: &Path) -> Result<FolderListResult> {
    list(request, Some(home.to_owned()), limits::PROJECT_TREE_ENTRIES)
}

#[test]
fn it_lists_the_home_folder_when_no_folder_is_named_folders_only_and_hidden_ones_last() {
    let home = home();
    let real = canonicalize(&home).unwrap();
    let result = listed(&asked(None, None), &home).unwrap();
    assert_eq!(result.path, real.to_str().unwrap());
    assert_eq!(result.parent.as_deref(), real.parent().unwrap().to_str());
    assert_eq!(result.folders, ["api", "Work", ".cache"]);
    assert!(!result.truncated);
}

#[test]
fn a_name_is_the_folder_inside_the_path_and_never_a_path_of_its_own() {
    let home = home();
    let inside = listed(&asked(Some(&home), Some("Work")), &home).unwrap();
    assert!(inside.path.ends_with("Work"));
    assert_eq!(inside.folders, ["inner"]);
    // With no path the name is inside the home folder.
    assert_eq!(listed(&asked(None, Some("Work")), &home).unwrap(), inside);
    for name in ["..", ".", "Work/inner", "Work/", "/etc"] {
        let refused = listed(&asked(Some(&home), Some(name)), &home).unwrap_err();
        assert_eq!(errors::kind(&refused), ErrorKind::InvalidParams, "{name}");
    }
}

#[test]
fn a_relative_path_a_missing_folder_and_a_file_are_refused() {
    let home = home();
    let kind = |request: FolderListParams| errors::kind(&listed(&request, &home).unwrap_err());
    assert_eq!(
        kind(asked(Some(Path::new("Work")), None)),
        ErrorKind::InvalidParams
    );
    assert_eq!(
        kind(asked(Some(&home.join("gone")), None)),
        ErrorKind::NotFound
    );
    assert_eq!(
        kind(asked(Some(&home.join("notes.txt")), None)),
        ErrorKind::InvalidParams
    );
    let no_home = list(&asked(None, None), None, 1).unwrap_err();
    assert_eq!(errors::kind(&no_home), ErrorKind::NotFound);
}

#[test]
fn the_root_has_no_parent_and_a_long_folder_is_cut_and_says_so() {
    let home = home();
    let root = home.ancestors().last().unwrap();
    assert_eq!(
        listed(&asked(Some(root), None), &home).unwrap().parent,
        None
    );
    let cut = list(&asked(Some(&home), None), None, 2).unwrap();
    assert_eq!(cut.folders, ["api", "Work"]);
    assert!(cut.truncated);
}

#[cfg(unix)]
#[test]
fn a_link_to_a_folder_is_a_folder_and_is_entered_where_it_leads() {
    use std::os::unix::fs::symlink;
    let home = home();
    symlink(home.join("Work"), home.join("linked")).unwrap();
    symlink(home.join("notes.txt"), home.join("to-a-file")).unwrap();
    symlink(home.join("gone"), home.join("dangling")).unwrap();
    let result = listed(&asked(None, None), &home).unwrap();
    assert_eq!(result.folders, ["api", "linked", "Work", ".cache"]);
    let through = listed(&asked(None, Some("linked")), &home).unwrap();
    assert!(through.path.ends_with("Work"), "{}", through.path);
}

#[test]
fn the_person_lists_and_is_told_the_engine_does_and_an_agent_may_not() {
    let (mut core, directory) = test_panes::core_with_workspace("folders");
    let _directory = Folder::new(directory);
    let (outbox, _receiver) = crate::outbox::channel();
    let person = core.connect(true, true, outbox).unwrap();
    let hello = json!({"jsonrpc":"2.0","id":1,"method":method::HELLO,"params":{
        "client":"test","clientVersion":"1","protocolVersion":1}});
    core.dispatch(&person, hello).unwrap();
    let offered = serde_json::to_value(EngineCapability::FolderList).unwrap();
    assert!(
        json!(core.capabilities())
            .as_array()
            .unwrap()
            .contains(&offered)
    );

    let home = home();
    let request = json!({"jsonrpc":"2.0","id":2,"method":method::FOLDER_LIST,
        "params":{"path": &home.to_str().unwrap()}});
    // Off the Core lock, and beside the requests behind it.
    let Outcome::Offload(offload) = core.dispatch(&person, request.clone()).unwrap() else {
        panic!("the listing held the Core lock");
    };
    assert!(offload.is_concurrent());
    let Outcome::Reply(reply) = offload.run_inline(&mut core).unwrap() else {
        panic!("no reply");
    };
    assert_eq!(reply["folders"], json!(["api", "Work", ".cache"]));

    core.clients.get_mut(&person).unwrap().actor = Some(Actor {
        role: Role::Agent,
        client: "test".into(),
        device_id: None,
        pane_id: None,
    });
    let Err(refused) = core.dispatch_inline(&person, request) else {
        panic!("an agent listed folders");
    };
    assert_eq!(errors::kind(&refused), ErrorKind::ForbiddenRole);
}

#[test]
fn a_listing_that_is_late_says_that_the_folder_was_not_read_in_time() {
    let (mut core, directory) = test_panes::core_with_workspace("folders-late");
    let _directory = Folder::new(directory);
    let Ok(Outcome::Offload(offload)) = request(&json!({})) else {
        panic!("the listing held the Core lock");
    };
    let (deadline, _work, late) = offload.into_parts();
    assert_eq!(deadline, LIST_TIMEOUT);
    let Err(error) = late(&mut core) else {
        panic!("a late listing was answered");
    };
    assert_eq!(errors::kind(&error), ErrorKind::FolderUnanswered);
}

#[test]
fn a_terminal_pane_may_not_list_folders() {
    let (mut core, directory) = test_panes::core_with_workspace("folders-terminal");
    let directory = Folder::new(directory);
    let pane = test_panes::insert_terminal_pane(&mut core, &directory, "shell", false);
    let binding = crate::pane_binding::binding_of(&core.engine_key, &core.panes[&pane].stored);
    let (outbox, _receiver) = crate::outbox::channel();
    let shell = core.connect(true, true, outbox).unwrap();
    let hello = json!({"jsonrpc":"2.0","id":1,"method":method::HELLO,"params":{
        "client":"hook","clientVersion":"1","protocolVersion":1,"binding":binding}});
    core.dispatch(&shell, hello).unwrap();
    let request = json!({"jsonrpc":"2.0","id":2,"method":method::FOLDER_LIST,"params":{}});
    let Err(refused) = core.dispatch(&shell, request) else {
        panic!("a terminal pane listed folders");
    };
    assert_eq!(errors::kind(&refused), ErrorKind::ForbiddenRole);
}

#[cfg(unix)]
#[test]
fn a_folder_this_account_may_not_read_is_refused() {
    use std::os::unix::fs::PermissionsExt;
    let home = home();
    let locked = home.join("Work");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    let refused = listed(&asked(Some(&locked), None), &home);
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(
        errors::kind(&refused.unwrap_err()),
        ErrorKind::InvalidParams
    );
}

// The file systems of macOS refuse such a name.
#[cfg(target_os = "linux")]
#[test]
fn a_name_that_is_not_text_is_left_out_and_the_list_says_it_is_not_whole() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
    let home = home();
    fs::create_dir(home.join(OsStr::from_bytes(b"caf\xe9"))).unwrap();
    let result = listed(&asked(None, None), &home).unwrap();
    assert_eq!(result.folders, ["api", "Work", ".cache"]);
    assert!(result.truncated);
}

#[cfg(windows)]
#[test]
fn a_drive_and_a_path_with_a_backslash_are_not_names() {
    for name in ["C:", "a\\b", "..\\x"] {
        assert!(plain_name(name).is_err(), "{name}");
    }
}
