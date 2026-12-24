//! The listeners of the agents' own programs, which the list of local servers leaves out
//! (contract 11): such a port serves the harness, not a project of the person.
//!
//! The supervisor starts an agent's program as the leader of its own process group, so the
//! helpers a harness starts share the group, while a command its shell tool runs is put in a
//! group of its own: a server the agent started for the person is listed. What cannot be told
//! (a group that cannot be read, an agent the engine no longer knows) is listed too, since a
//! harness port shown by mistake is noise and a project server hidden by mistake is a lost
//! feature.

use crate::{core::Core, errors::Result};
use soyeht_protocol::PaneState;
use soyeht_web::LocalServerScan;
use std::collections::{BTreeMap, BTreeSet};

/// The process group of each listener in `listeners`, without those that cannot be read.
/// System calls, so it runs off the Core lock.
pub(super) fn listener_groups(listeners: &[u8]) -> Result<BTreeMap<u32, u32>> {
    let mut groups = BTreeMap::new();
    for pid in LocalServerScan::listener_pids(listeners)? {
        // A process that ended since it was seen has no group to read, and Windows has no
        // groups: neither listener is known to be an agent's, so both stay listed.
        if let Ok(group) = soyeht_platform::process::group_of(pid) {
            groups.insert(pid, group);
        }
    }
    Ok(groups)
}

/// Whether the listener `pid` is one of the `programs` of the agents, or runs in the process
/// group of one.
pub(super) fn is_an_agents(
    pid: u32,
    groups: &BTreeMap<u32, u32>,
    programs: &BTreeSet<u32>,
) -> bool {
    programs.contains(&pid)
        || groups
            .get(&pid)
            .is_some_and(|group| programs.contains(group))
}

impl Core {
    /// The processes that run an agent's program now: that of each agent pane whose process
    /// has not ended, and the candidate of each harness switch in flight.
    pub(crate) fn agent_program_pids(&self) -> BTreeSet<u32> {
        self.agents
            .iter()
            .filter_map(|(id, _)| self.panes.get(id))
            .filter(|pane| pane.stored.pane.state != PaneState::Dead)
            .filter_map(|pane| pane.stored.pane.pid)
            .chain(self.agents.candidate_pids())
            .collect()
    }
}

#[cfg(all(test, unix))]
mod tests {
    use crate::{
        ports::{PortScanError, PortScanObservation, PortScanPort},
        test_panes::{core_with_agent, insert_terminal_pane},
        web::Service,
    };
    use soyeht_platform::process::{group_of, kill_tree};
    use std::{
        io::{BufRead, BufReader},
        os::unix::process::CommandExt,
        process::{Child, Command, Stdio},
    };

    /// A shell that leads its own process group, as an agent's program and a terminal's shell
    /// do, with a child in that group and one in a group of its own, as a command an agent's
    /// shell tool runs. Everything it started ends with it.
    struct Program {
        leader: Child,
        helper: u32,
        command: u32,
    }

    impl Program {
        fn start() -> Self {
            let mut leader = Command::new("bash")
                .args([
                    "-c",
                    "sleep 60 >/dev/null & echo $!; set -m; sleep 60 >/dev/null & echo $!; wait",
                ])
                .process_group(0)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            let mut lines = BufReader::new(leader.stdout.take().unwrap()).lines();
            let mut next = || lines.next().unwrap().unwrap().parse::<u32>().unwrap();
            let program = Self {
                helper: next(),
                command: next(),
                leader,
            };
            // What the tests rest on: who shares the leader's group.
            assert_eq!(group_of(program.helper).unwrap(), program.pid());
            assert_ne!(group_of(program.command).unwrap(), program.pid());
            program
        }

        fn pid(&self) -> u32 {
            self.leader.id()
        }
    }

    impl Drop for Program {
        fn drop(&mut self) {
            kill_tree(self.leader.id());
            self.leader.wait().unwrap();
        }
    }

    /// What `lsof` says when each of `listeners`, a process and its port, listens.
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

    /// The ports the engine lists, with `agent` as the program of its one agent pane, after
    /// `change` to that pane's record.
    fn listed(
        agent: &Program,
        listeners: &[(u32, u16)],
        change: impl FnOnce(&mut crate::core::Core),
    ) -> Vec<u32> {
        let (mut core, directory) = core_with_agent(&[]);
        core.panes.get_mut("agent").unwrap().stored.pane.pid = Some(agent.pid());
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
        let (agent, person) = (Program::start(), Program::start());
        let listeners = [(agent.pid(), 4096), (person.pid(), 8765)];
        assert_eq!(listed(&agent, &listeners, |_| {}), [8765]);
    }

    #[test]
    fn what_runs_in_the_group_of_the_agents_program_is_left_out() {
        let (agent, person) = (Program::start(), Program::start());
        let listeners = [(agent.helper, 4096), (person.pid(), 8765)];
        assert_eq!(listed(&agent, &listeners, |_| {}), [8765]);
    }

    #[test]
    fn a_server_the_agent_started_in_a_group_of_its_own_stays() {
        let agent = Program::start();
        let listeners = [(agent.helper, 4096), (agent.command, 5173)];
        assert_eq!(listed(&agent, &listeners, |_| {}), [5173]);
    }

    #[test]
    fn a_server_started_in_a_terminal_pane_stays() {
        let (agent, shell) = (Program::start(), Program::start());
        let listeners = [(agent.pid(), 4096), (shell.command, 8765)];
        let ports = listed(&agent, &listeners, |core| {
            let root = std::path::PathBuf::from(&core.panes["agent"].stored.pane.cwd);
            let id = insert_terminal_pane(core, &root, "terminal", false);
            core.panes.get_mut(&id).unwrap().stored.pane.pid = Some(shell.pid());
        });
        assert_eq!(ports, [8765]);
    }

    /// The id of an ended agent's process may be another program's by now.
    #[test]
    fn an_agent_that_ended_filters_nothing() {
        let agent = Program::start();
        let listeners = [(agent.pid(), 4096), (agent.helper, 4097)];
        assert_eq!(listed(&agent, &listeners, |_| {}), Vec::<u32>::new());
        let ended = listed(&agent, &listeners, |core| {
            core.panes.get_mut("agent").unwrap().stored.pane.state =
                soyeht_protocol::PaneState::Dead;
        });
        assert_eq!(ended, [4096, 4097]);
        let gone = listed(&agent, &listeners, |core| {
            core.panes.remove("agent");
        });
        assert_eq!(gone, [4096, 4097]);
    }

    #[test]
    fn a_listener_whose_group_cannot_be_read_stays() {
        let agent = Program::start();
        let mut ended = Command::new("sleep")
            .arg("60")
            .process_group(i32::try_from(agent.pid()).unwrap())
            .spawn()
            .unwrap();
        ended.kill().unwrap();
        ended.wait().unwrap();
        assert!(group_of(ended.id()).is_err());
        let listeners = [(agent.pid(), 4096), (ended.id(), 3000)];
        assert_eq!(listed(&agent, &listeners, |_| {}), [3000]);
    }
}
