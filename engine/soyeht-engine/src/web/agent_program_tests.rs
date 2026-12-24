//! The list of local servers leaves out the port of an agent's own program (contract 11).

use crate::{
    core::Core,
    ports::{PortScanError, PortScanObservation, PortScanPort},
    test_panes::{core_with_agent, insert_terminal_pane},
    web::Service,
};

/// The process of the agent pane's program.
const AGENT: u32 = 101;
/// A process no pane knows of.
const OTHER: u32 = 202;

/// What `lsof` says when each of these, a process and its port, listens.
struct Listening(Vec<(u32, u16)>);

impl PortScanPort for Listening {
    fn scan(&mut self) -> Result<PortScanObservation, PortScanError> {
        let mut listeners = String::new();
        let mut directories = String::new();
        for (pid, port) in &self.0 {
            listeners.push_str(&format!("p{pid}\0cnode\0n127.0.0.1:{port}\0"));
            directories.push_str(&format!("p{pid}\0fcwd\0n/tmp/site\0"));
        }
        Ok(PortScanObservation {
            listeners: listeners.into_bytes(),
            directories: directories.into_bytes(),
        })
    }
}

/// The ports the engine lists, with `agent` as the process of its one agent pane, after
/// `change` to its state.
fn listed(agent: u32, listeners: &[(u32, u16)], change: impl FnOnce(&mut Core)) -> Vec<u32> {
    let (mut core, directory) = core_with_agent(&[]);
    core.panes.get_mut("agent").unwrap().stored.pane.pid = Some(agent);
    change(&mut core);
    core.web = Service::new(Box::new(Listening(listeners.to_vec())));
    core.advance_local_servers().unwrap();
    let ports: Vec<u32> = core
        .web
        .servers()
        .iter()
        .map(|server| server.port)
        .collect();
    crate::test_paths::remove_after(core, directory);
    ports
}

#[test]
fn the_agents_own_program_is_left_out() {
    let listeners = [(AGENT, 4200), (OTHER, 8765)];
    assert_eq!(listed(AGENT, &listeners, |_| {}), [8765]);
}

/// The limit of the rule: only the program's own process is known to be the harness. The
/// processes are real, so a rule that came to follow a process tree would fail here.
#[cfg(unix)]
#[test]
fn a_listener_in_a_child_of_the_agents_program_stays() {
    use std::{
        io::{BufRead, BufReader},
        process::{Command, Stdio},
    };
    // The child reads the input the program was given, so both end when it closes.
    let mut program = Command::new("sh")
        .args(["-c", "exec 3<&0; cat <&3 >/dev/null & echo $!; wait"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(program.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let child = line.trim().parse::<u32>().unwrap();
    let listeners = [(program.id(), 4200), (child, 5173)];
    let ports = listed(program.id(), &listeners, |_| {});
    drop(program.stdin.take());
    program.wait().unwrap();
    assert_eq!(ports, [5173]);
}

#[test]
fn a_server_started_in_a_terminal_pane_stays() {
    const SHELL: u32 = 303;
    let listeners = [(AGENT, 4200), (SHELL, 8765)];
    let ports = listed(AGENT, &listeners, |core| {
        let root = std::path::PathBuf::from(&core.panes["agent"].stored.pane.cwd);
        let id = insert_terminal_pane(core, &root, "terminal", false);
        core.panes.get_mut(&id).unwrap().stored.pane.pid = Some(SHELL);
    });
    assert_eq!(ports, [8765]);
}

#[test]
fn an_agent_that_ended_filters_nothing() {
    let listeners = [(AGENT, 4200)];
    let ended = listed(AGENT, &listeners, |core| {
        core.panes.get_mut("agent").unwrap().stored.pane.state = soyeht_protocol::PaneState::Dead;
    });
    assert_eq!(ended, [4200]);
    let gone = listed(AGENT, &listeners, |core| {
        core.panes.remove("agent");
    });
    assert_eq!(gone, [4200]);
}

/// A pid kept in a pane's record, from before a restart or after the pane closed, may be
/// another program's by now.
#[test]
fn a_pid_with_no_process_behind_it_filters_nothing() {
    let listeners = [(AGENT, 4200)];
    let closed = listed(AGENT, &listeners, |core| {
        core.panes.get_mut("agent").unwrap().stored.closed = true;
    });
    assert_eq!(closed, [4200]);
    let without_instance = listed(AGENT, &listeners, |core| {
        core.panes.get_mut("agent").unwrap().stored.instance_id = None;
    });
    assert_eq!(without_instance, [4200]);
}
