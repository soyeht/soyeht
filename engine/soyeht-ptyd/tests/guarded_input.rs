//! An input that is written only while the program it is meant for has the terminal, asked of a
//! real supervisor (ADR 0205).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use base64::{Engine as _, engine::general_purpose::STANDARD};
use soyeht_platform::local::connect_proved;
use soyeht_protocol::frame::{read_json, write_json};
use soyeht_ptyd::{client::Client, wire::*, wire_kind};
use std::path::Path;
use uuid::Uuid;

mod support;
use support::*;

/// The line a person types in the pane's shell to start the stand-in for a harness: a program that
/// writes each line it is given to `received`, until [`END`].
const PROGRAM: &str = if cfg!(windows) {
    "powershell.exe -NoProfile -Command \"while (($l = [Console]::ReadLine()) -ne 'end') \
     { Add-Content -Path received -Value $l }\"\r"
} else {
    "cat > received\r"
};
/// What makes that program end.
const END: &str = if cfg!(windows) { "end\r" } else { "\x04" };

fn lists_the_feature(client: &Client) -> bool {
    client
        .features
        .iter()
        .any(|name| name == FEATURE_GUARDED_INPUT)
}

fn foreground(client: &mut Client, instance: &Instance) -> Vec<Program> {
    let instance_ids = vec![instance.instance_id.clone()];
    let Response::Foregrounds(found) = client
        .request(Request::Foreground { instance_ids })
        .unwrap()
    else {
        panic!("expected foregrounds");
    };
    found
        .into_iter()
        .flat_map(|terminal| terminal.programs)
        .collect()
}

fn guarded(instance: &Instance, text: &str, expected_pid: u32, key: &str) -> Request {
    Request::GuardedInput {
        instance_id: instance.instance_id.clone(),
        bytes: STANDARD.encode(text),
        operation_key: key.into(),
        fingerprint: "test".into(),
        expected_pid,
    }
}

/// Sends `text` for `expected_pid` alone. True when it was written whole, false when it was refused
/// because that process does not have the terminal; any other answer fails the test.
fn write_for(client: &mut Client, instance: &Instance, text: &str, expected_pid: u32) -> bool {
    let request = guarded(instance, text, expected_pid, &Uuid::new_v4().to_string());
    match client.request(request).unwrap() {
        Response::Accepted { bytes } if bytes == text.len() => true,
        Response::Error { kind, .. } if kind == wire_kind::FOREGROUND_CHANGED => false,
        response => panic!("unexpected answer: {response:?}"),
    }
}

fn lines(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// A shell in a terminal with the stand-in started from it, and the stand-in's pid.
fn shell_with_program(daemon: &Daemon, client: &mut Client) -> (Instance, u32) {
    let shell = spawn(client, daemon.shell());
    input(client, &shell.instance_id, PROGRAM);
    let mut pid = 0;
    eventually("the program never had the terminal", || {
        pid = foreground(client, &shell)
            .iter()
            .find(|program| {
                let named = |path: &String| {
                    let path = path.to_ascii_lowercase();
                    path.ends_with("cat") || path.ends_with("powershell.exe")
                };
                program.pid != shell.pid
                    && (program.arguments.first().is_some_and(named)
                        || program.executable.as_ref().is_some_and(named))
            })
            .map_or(0, |program| program.pid);
        pid != 0
    });
    (shell, pid)
}

/// Ends the stand-in with an input of its own and waits for the terminal to be the shell's.
fn end_program(client: &mut Client, shell: &Instance, program: u32) {
    assert!(write_for(client, shell, END, program));
    eventually("the program never ended", || {
        foreground(client, shell)
            .iter()
            .all(|found| found.pid != program)
    });
}

/// An input with no guard is the shell's, as it always was. Once the shell has run it, it has read
/// everything written before it, and none of that was the command a refused input held.
fn assert_only_typed_input_ran(daemon: &Daemon, client: &mut Client, shell: &Instance) {
    input(client, &shell.instance_id, "echo x> typed\r");
    eventually("the shell never ran what was typed", || {
        daemon.directory.join("typed").exists()
    });
    assert!(!daemon.directory.join("run-by-the-shell").exists());
}

#[test]
fn an_input_for_a_program_reaches_it_and_never_the_shell_behind_it() {
    let (daemon, mut client) = Daemon::start();
    assert!(lists_the_feature(&client));
    let (shell, program) = shell_with_program(&daemon, &mut client);
    let received = daemon.directory.join("received");

    assert!(write_for(&mut client, &shell, "first\r", program));
    eventually("the program never read its input", || {
        lines(&received) == ["first"]
    });

    // A process that does not have the terminal: on Unix the shell, which waits behind the program;
    // on Windows, where the job is all there is to ask, one outside it.
    let other = if cfg!(windows) {
        daemon.child.id()
    } else {
        shell.pid
    };
    assert!(!write_for(&mut client, &shell, "refused\r", other));
    assert!(!write_for(&mut client, &shell, "refused\r", 0));
    assert!(write_for(&mut client, &shell, "second\r", program));
    eventually("the program never read its second input", || {
        lines(&received).len() == 2
    });
    assert_eq!(lines(&received), ["first", "second"]);

    // The program ends between two inputs that name it.
    end_program(&mut client, &shell, program);
    assert!(!write_for(
        &mut client,
        &shell,
        "echo x> run-by-the-shell\r",
        program
    ));
    assert_only_typed_input_ran(&daemon, &mut client, &shell);
    assert_eq!(lines(&received), ["first", "second"]);
}

#[test]
fn a_refused_input_leaves_no_receipt_and_an_accepted_one_is_answered_again() {
    let (daemon, mut client) = Daemon::start();
    let (shell, program) = shell_with_program(&daemon, &mut client);
    let refused = client.request(guarded(&shell, "once\r", 0, "key")).unwrap();
    assert!(
        matches!(&refused, Response::Error { kind, .. } if kind == wire_kind::FOREGROUND_CHANGED)
    );
    let Response::InputReceipts(receipts) = client.request(Request::PendingInputs).unwrap() else {
        panic!("expected receipts");
    };
    assert!(!receipts.contains(&"key".to_owned()));

    // Nothing was written, so the same operation may be tried again...
    let written = client
        .request(guarded(&shell, "once\r", program, "key"))
        .unwrap();
    assert!(matches!(written, Response::Accepted { bytes: 5 }));
    end_program(&mut client, &shell, program);
    // ...and once it was written, a repeat is told so, whatever the terminal runs by then.
    let repeated = client
        .request(guarded(&shell, "once\r", program, "key"))
        .unwrap();
    assert!(matches!(repeated, Response::Accepted { bytes: 5 }));
    assert_eq!(lines(&daemon.directory.join("received")), ["once"]);
}

#[test]
fn the_guard_holds_for_an_engine_that_connects_later_and_after_a_restart_of_the_supervisor() {
    let (mut daemon, mut client) = Daemon::start();
    let (shell, program) = shell_with_program(&daemon, &mut client);
    drop(client);
    // A new engine finds the process the earlier one started.
    let mut client = daemon.connect(2);
    assert!(lists_the_feature(&client));
    assert!(!write_for(&mut client, &shell, "refused\r", 0));
    assert!(write_for(&mut client, &shell, "adopted\r", program));
    eventually("the program never read its input", || {
        lines(&daemon.directory.join("received")) == ["adopted"]
    });
    drop(client);
    daemon.child.kill().unwrap();
    daemon.child.wait().unwrap();
    daemon.child = Daemon::launch(&daemon.directory);
    assert!(lists_the_feature(&daemon.connect(3)));
}

/// A paste can be longer than the room a terminal has. The answers add up to what of it the
/// terminal took, which is how the engine knows where a refusal cut it.
#[cfg(unix)]
#[test]
fn a_terminal_that_is_full_says_how_much_of_a_guarded_input_it_took() {
    let (daemon, mut client) = Daemon::start();
    let mut config = daemon.shell();
    config.argv = ["/bin/sh", "-c", "stty raw -echo; echo ready; exec sleep 60"]
        .map(String::from)
        .to_vec();
    let instance = spawn(&mut client, config);
    wait_text(&mut client, &instance.instance_id, &mut 0, "ready");
    let text = "x".repeat(16_000);
    let mut taken = Vec::new();
    // Nobody reads the terminal, so its room runs out.
    let last = loop {
        let key = format!("part-{}", taken.len());
        let request = || guarded(&instance, &text, instance.pid, &key);
        let Response::Accepted { bytes } = client.request(request()).unwrap() else {
            panic!("a guarded input was refused");
        };
        taken.push(bytes);
        if bytes < text.len() {
            let repeated = client.request(request()).unwrap();
            assert!(matches!(repeated, Response::Accepted { bytes: again } if again == bytes));
        }
        if bytes == 0 {
            break taken.len();
        }
        assert!(taken.len() < 100, "the terminal never filled: {taken:?}");
    };
    assert!(taken.iter().sum::<usize>() > 0);
    // Refused and full are different answers.
    assert!(!write_for(&mut client, &instance, &text, 0), "after {last}");
    close(&mut client, &instance);
}

#[test]
fn a_process_with_no_terminal_takes_no_guarded_input() {
    let (daemon, mut client) = Daemon::start();
    let mut config = daemon.shell();
    config.kind = ProcessKind::PipesAcp;
    let process = spawn(&mut client, config);
    let answer = client
        .request(guarded(&process, "x", process.pid, "key"))
        .unwrap();
    assert!(
        matches!(&answer, Response::Error { kind, .. } if kind == wire_kind::WRONG_PROCESS_KIND),
        "{answer:?}"
    );
    close(&mut client, &process);
}

/// What a supervisor from before the guard does with a guarded input: this one is sent a request it
/// does not know either. It ends the connection and writes nothing, so an engine that forgot to look
/// for the feature cannot type into a shell.
#[test]
fn a_supervisor_that_does_not_know_the_request_writes_nothing() {
    let (daemon, mut client) = Daemon::start();
    let shell = spawn(&mut client, daemon.shell());
    drop(client);
    let mut stream = connect_proved(&daemon.directory.join("ptyd.sock")).unwrap();
    let hello = serde_json::json!({"method":"hello",
        "params":{"version":VERSION,"engine_generation":2}});
    write_json(&mut stream, &hello).unwrap();
    let welcome: Option<serde_json::Value> = read_json(&mut stream).unwrap();
    assert_eq!(welcome.unwrap()["status"], "welcome");
    let mut request =
        serde_json::to_value(guarded(&shell, "echo x> run-by-the-shell\r", 1, "key")).unwrap();
    assert_eq!(request["method"], "guarded_input");
    request["method"] = "an_input_of_a_later_version".into();
    write_json(&mut stream, &request).unwrap();
    let answer = read_json::<serde_json::Value>(&mut stream);
    assert!(!matches!(answer, Ok(Some(_))), "{answer:?}");

    let mut client = daemon.connect(3);
    assert_only_typed_input_ran(&daemon, &mut client, &shell);
}
