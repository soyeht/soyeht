use super::*;
use crate::testing::{cases, vector};
use serde_json::Value;

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|text| text.as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn the_arguments_for_each_target_are_the_vectors_and_never_read_a_target_as_an_option() {
    let file = vector("ssh-route");
    for case in cases("ssh-route", "targets") {
        let text = case["text"].as_str().unwrap();
        let target = Target::parse(text).unwrap_or_else(|| panic!("{text} is a target"));
        assert_eq!(target.arguments(), strings(&case["arguments"]), "{text}");
        assert_eq!(target.command(), case["shown"], "{text}");
        let arguments = target.arguments();
        let destination = arguments.len() - 2;
        assert_eq!(arguments[destination - 1], "--", "{text}");
        assert_eq!(arguments[arguments.len() - 1], file["command"]);
    }
}

#[test]
fn what_is_not_a_target_never_reaches_ssh() {
    for case in cases("ssh-route", "refused") {
        let text = case["text"].as_str().unwrap();
        assert_eq!(Target::parse(text), None, "{text:?}: {}", case["why"]);
    }
}

/// What a login and the bridge write, as the vector spells it out.
fn written(case: &Value) -> Vec<u8> {
    match case["repeats"].as_str() {
        Some(unit) => {
            let times = usize::try_from(case["times"].as_u64().unwrap()).unwrap();
            let then = case["then"].as_str().unwrap();
            format!("{}{then}", unit.repeat(times)).into_bytes()
        }
        None => case["reads"].as_str().unwrap().as_bytes().to_vec(),
    }
}

/// Reads `bytes` in pieces of `size` and says what they meant, with the frames that followed the
/// greeting in the piece it was in.
fn read_in_pieces(bytes: &[u8], size: usize) -> Greeting {
    let mut preamble = Preamble::default();
    for piece in bytes.chunks(size) {
        match preamble.read(piece) {
            Greeting::Waiting => {}
            answer => return answer,
        }
    }
    Greeting::Waiting
}

#[test]
fn the_greeting_is_found_wherever_the_reads_cut_the_stream() {
    for case in cases("ssh-route", "greetings") {
        let bytes = written(&case);
        for size in [bytes.len().max(1), 7, 1] {
            let answer = read_in_pieces(&bytes, size);
            let wanted = match case["is"].as_str().unwrap() {
                "bridge" => {
                    let Greeting::Bridge { frames } = &answer else {
                        panic!("{:?}: {answer:?}", case["why"]);
                    };
                    // The rest of the piece the greeting was in is the start of the frames.
                    let all = case["frames"].as_str().unwrap().as_bytes();
                    assert!(all.starts_with(frames), "{:?}", case["reads"]);
                    if size == bytes.len() {
                        assert_eq!(frames, all);
                    }
                    continue;
                }
                "waiting" => Greeting::Waiting,
                "version" => Greeting::Version,
                _ => Greeting::NotSoyeht,
            };
            assert_eq!(answer, wanted, "{:?} in pieces of {size}", case["why"]);
        }
    }
}

#[test]
fn every_end_of_a_route_has_the_reason_of_the_vector() {
    for case in cases("ssh-route", "outcomes") {
        let stderr = case["stderr"].as_str().unwrap();
        let exit = Exit {
            greeted: case["afterGreeting"].as_bool().unwrap(),
            spawned: case["spawned"].as_bool().unwrap(),
            status: case["status"]
                .as_i64()
                .map(|status| i32::try_from(status).unwrap()),
            ended_by_client: false,
            stderr,
        };
        assert_eq!(exit.reason().name(), case["reason"], "{case}");
    }
}

#[test]
fn the_reasons_and_the_ones_a_timer_dials_again_are_the_vectors() {
    let file = vector("ssh-route");
    let all = [
        Reason::Ended,
        Reason::Unreachable,
        Reason::NeedsLogin,
        Reason::HostKey,
        Reason::SshUnusable,
        Reason::NotInstalled,
        Reason::NotRegistered,
        Reason::NotStarted,
        Reason::Refused,
        Reason::Failed,
        Reason::Version,
        Reason::NotSoyeht,
    ];
    let names: Vec<String> = all.iter().map(|reason| reason.name()).collect();
    assert_eq!(names, strings(&file["reasons"]));
    let mut retried: Vec<String> = all
        .iter()
        .filter(|reason| reason.retried_by_timer())
        .map(|reason| reason.name())
        .collect();
    retried.sort_unstable();
    let mut wanted = strings(&file["retried"]);
    wanted.sort_unstable();
    assert_eq!(retried, wanted);
    assert!(all.iter().all(|reason| !reason.text().is_empty()));
}

#[test]
fn an_end_the_client_made_is_unreachable_whatever_status_the_system_gives_a_killed_program() {
    // Windows ends a killed program with an ordinary code: the client's own record decides.
    for status in [Some(1), Some(255), Some(0), None] {
        let exit = Exit {
            greeted: false,
            spawned: true,
            status,
            ended_by_client: true,
            stderr: "",
        };
        assert_eq!(exit.reason(), Reason::Unreachable, "{status:?}");
    }
}

#[test]
fn a_failure_of_the_bridge_names_its_kind() {
    let exit = |stderr| Exit {
        greeted: false,
        spawned: true,
        status: Some(1),
        ended_by_client: false,
        stderr,
    };
    let line = "{\"event\":\"cli.connect_failed\",\"kind\":\"data_directory\"}";
    assert_eq!(exit(line).bridge_kind().as_deref(), Some("data_directory"));
    assert_eq!(exit("sh: not found").bridge_kind(), None);
}

/// A program that stands for `ssh`: a shell script, started as `ssh` is, with the arguments of a
/// target.
#[cfg(unix)]
mod fake_ssh {
    use super::*;
    use std::{io::Read, io::Write, os::unix::fs::PermissionsExt, path::PathBuf, sync::Arc};

    pub(super) fn program(name: &str, body: &str) -> (PathBuf, PathBuf) {
        let directory =
            std::env::temp_dir().join(format!("soyeht-fake-ssh-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("ssh");
        // Written while no other program starts, so that none of them holds the file open.
        soyeht_process::starting("fixture", || {
            std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        })
        .unwrap();
        (path, directory)
    }

    fn target() -> Target {
        Target::parse("ana@gpu-box:2222").unwrap()
    }

    #[test]
    fn what_follows_the_greeting_is_the_stream_and_what_precedes_it_is_dropped() {
        let (path, directory) = program(
            "stream",
            "printf 'Last login: Mon\\n\\nsoyeht-connect 1\\nFRAMES'; exec cat",
        );
        let (mut link, ssh) = connect(&path, &target(), &Arc::default()).unwrap();
        let mut read = vec![0; 6];
        link.reader.read_exact(&mut read).unwrap();
        assert_eq!(read, b"FRAMES");
        // What the client writes reaches the program's standard input, and its answer comes back.
        link.writer.write_all(b"ping").unwrap();
        link.writer.flush().unwrap();
        let mut echoed = vec![0; 4];
        link.reader.read_exact(&mut echoed).unwrap();
        assert_eq!(echoed, b"ping");
        (link.close)();
        assert_eq!(link.reader.read(&mut echoed).unwrap(), 0);
        drop(ssh);
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn ssh_gets_the_arguments_of_the_target_one_by_one_and_no_shell_reads_them() {
        let (path, directory) = program(
            "arguments",
            "printf '%s\\n' \"$@\" > \"$0.arguments\"; printf 'soyeht-connect 1\\n'; exec cat",
        );
        let (link, ssh) = connect(&path, &target(), &Arc::default()).unwrap();
        let written = std::fs::read_to_string(directory.join("ssh.arguments")).unwrap();
        assert_eq!(
            written.lines().collect::<Vec<_>>(),
            target()
                .arguments()
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>()
        );
        drop((link, ssh));
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn a_route_that_never_greets_ends_with_the_reason_its_exit_gives() {
        let line = |kind: &str| {
            format!("echo '{{\"event\":\"cli.connect_failed\",\"kind\":\"{kind}\"}}' >&2")
        };
        let cases = [
            (
                "echo 'x: Permission denied (publickey).' >&2; exit 255",
                Reason::NeedsLogin,
                None,
            ),
            (
                "echo 'Host key verification failed.' >&2; exit 255",
                Reason::HostKey,
                None,
            ),
            (
                "echo 'ssh: connect to host x port 22: Connection refused' >&2; exit 255",
                Reason::Unreachable,
                None,
            ),
            (
                "echo 'sh: soyeht: not found' >&2; exit 127",
                Reason::NotInstalled,
                None,
            ),
            (
                &format!("{}; exit 5", line("not_registered")),
                Reason::NotRegistered,
                Some("not_registered"),
            ),
            (
                &format!("{}; exit 1", line("data_directory")),
                Reason::Failed,
                Some("data_directory"),
            ),
            (
                "printf 'a page of news\\n'; exit 0",
                Reason::NotSoyeht,
                None,
            ),
            // A bridge of a later version: `ssh` is ended, it does not have to end itself.
            (
                "printf 'soyeht-connect 2\\n'; exec sleep 30",
                Reason::Version,
                None,
            ),
        ];
        for (index, (body, reason, kind)) in cases.iter().enumerate() {
            let (path, directory) = program(&format!("ends{index}"), body);
            let Err(end) = connect(&path, &target(), &Arc::default()) else {
                panic!("{body} did not end");
            };
            assert_eq!(end.reason, *reason, "{body}");
            assert_eq!(end.kind.as_deref(), *kind, "{body}");
            std::fs::remove_dir_all(&directory).unwrap();
        }
    }

    #[test]
    fn a_program_that_cannot_start_is_ssh_unusable() {
        let missing = std::env::temp_dir().join("soyeht-no-such-ssh");
        let Err(end) = connect(&missing, &target(), &Arc::default()) else {
            panic!("a missing program started");
        };
        assert_eq!(end.reason, Reason::SshUnusable);
    }
}
