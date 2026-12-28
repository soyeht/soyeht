use super::*;
use crate::test_paths::scratch_folder;
use soyeht_protocol::readiness::HARNESSES;
use std::path::PathBuf;

const CODEX: &str = HARNESSES[1].id;

fn program(executable: Option<&str>, command: &str) -> Program {
    Program {
        pid: 1,
        parent: None,
        executable: executable.map(str::to_owned),
        arguments: command.split(' ').map(str::to_owned).collect(),
    }
}

/// The command lines of 0.179.0 as they were seen on Linux, the home folder aside, and the forms
/// its options allow.
#[test]
fn the_shared_server_is_told_by_its_name_and_where_it_listens() {
    let daemon = "/home/x/.codex/packages/app-server-daemon/releases/0.179.0-x86_64-unknown-linux-musl/bin/codex";
    for (executable, command) in [
        (
            Some(daemon),
            format!(
                "{daemon} app-server --listen unix:// --analytics-default-enabled --managed-daemon"
            ),
        ),
        (None, "codex app-server --listen unix://".into()),
        (None, "codex app-server --listen=unix:///run/x.sock".into()),
        (
            None,
            "codex -c a=b app-server --listen ws://127.0.0.1:9".into(),
        ),
        (
            Some(r"C:\x\codex.exe"),
            "x app-server --listen unix://".into(),
        ),
    ] {
        let by = shared_server(&program(executable, &command));
        assert_eq!(
            by.unwrap().private_command,
            "codex --no-daemon",
            "{command}"
        );
    }
    for command in [
        "codex",
        "codex --no-daemon",
        // The private server of one program, which passes on that program's own environment.
        "codex app-server",
        "codex app-server --analytics-default-enabled",
        "codex app-server --listen stdio://",
        "codex app-server --listen",
        "codex app-server daemon pid-update-loop",
        "other app-server --listen unix://",
        "claude app-server --listen unix://",
        "codex exec --listen unix://",
    ] {
        assert_eq!(shared_server(&program(None, command)), None, "{command}");
    }
    let nameless = Program {
        arguments: vec![],
        ..program(None, "")
    };
    assert_eq!(shared_server(&nameless), None);
}

#[test]
fn the_harness_is_started_without_it_only_from_the_release_that_knows_how() {
    let installer = |release: &str| {
        PathBuf::from(format!(
            "/home/x/.codex/packages/standalone/releases/{release}/bin/codex"
        ))
    };
    let cask =
        |release: &str| PathBuf::from(format!("/opt/homebrew/Caskroom/codex/{release}/codex"));
    let flag = Some("--no-daemon");
    for (program, expected) in [
        (installer("0.156.0-x86_64-unknown-linux-musl"), flag),
        (installer("0.179.0-aarch64-apple-darwin"), flag),
        (installer("0.155.1-x86_64-unknown-linux-musl"), None),
        (cask("0.169.0"), flag),
        (cask("0.99.0"), None),
        // No release can be told: an earlier one would refuse to start with the option.
        (PathBuf::from("/usr/local/bin/codex"), None),
    ] {
        assert_eq!(
            without_shared_server(CODEX, &program),
            expected,
            "{program:?}"
        );
    }
    assert_eq!(without_shared_server(HARNESSES[0].id, &cask("9.0.0")), None);
}

#[test]
fn the_release_of_an_npm_install_is_the_one_its_manifest_says() {
    for (release, expected) in [("0.179.0", Some("--no-daemon")), ("0.155.0", None)] {
        let folder = scratch_folder("shared-server");
        let package = folder.join("lib/node_modules/@openai/codex");
        std::fs::create_dir_all(package.join("bin")).unwrap();
        let manifest = format!(r#"{{"name":"@openai/codex","version":"{release}"}}"#);
        std::fs::write(package.join("package.json"), manifest).unwrap();
        let program = package.join("bin/codex.js");
        std::fs::write(&program, "").unwrap();
        assert_eq!(
            without_shared_server(CODEX, &program),
            expected,
            "{release}"
        );
        // On Windows npm writes a script beside the packages and not a link into one.
        let shim = folder.join("lib/codex.cmd");
        std::fs::write(&shim, "").unwrap();
        assert_eq!(without_shared_server(CODEX, &shim), expected, "{release}");
    }
}
