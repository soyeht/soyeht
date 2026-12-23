//! Which pane a command that sends a message speaks for (ADR 0223).
//!
//! A program of a terminal pane proves its pane with the binding in its environment (ADR 0165).
//! A harness that keeps one server for every pane it runs in breaks that: the server has the
//! environment of the pane that started it, and it is the server that runs the commands of all of
//! them. Such a command holds a good binding of the wrong pane. What tells it is its line of
//! parents, which holds the server, so a message is accepted only once that line was read.
//!
//! This guards against a mistake and not against an attack: a program that wants to can leave the
//! line of its parents, as any program that detaches does.

use crate::{
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
    offload::Offload,
    pane_binding::require_current,
    terminal_foreground::{self, SharedBy},
};
use serde_json::Value;
use soyeht_platform::{
    local::asynchronous::{Stream, peer_process},
    log,
    process::inspect::{self, Link, Program},
};
use soyeht_protocol::method;
use std::{io, sync::Arc, time::Duration};

/// The most parents that are looked at. A command stands a few below its pane's process.
const MAX_PARENTS: usize = 64;
/// How often a line that changes while it is read is read again.
const TRIES: usize = 3;
/// The whole read is a few calls to the system for each parent.
const READ_TIMEOUT: Duration = Duration::from_secs(5);

/// The processes of the computer, one at a time.
pub trait Processes: Send + Sync {
    /// Where a process stands: `NotFound` for one that is gone, `PermissionDenied` for one the
    /// system keeps to its user.
    fn link(&self, pid: u32) -> io::Result<Link>;
    /// What it runs.
    fn program(&self, pid: u32) -> io::Result<Program>;
}

/// The processes the system lists.
struct SystemProcesses;

impl Processes for SystemProcesses {
    fn link(&self, pid: u32) -> io::Result<Link> {
        inspect::link(pid)
    }

    fn program(&self, pid: u32) -> io::Result<Program> {
        inspect::program(pid)
    }
}

/// The process that opened a connection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PeerProcess {
    /// Nothing names it: the connection came over a network, or this system's local endpoint is
    /// one that names no process (Windows).
    #[default]
    Unnamed,
    /// The system names the processes of its connections, and it did not name this one or the
    /// process had ended by then.
    Unknown,
    Known {
        pid: u32,
        /// With the pid, what tells it from a later process of the same number.
        started: u64,
    },
}

impl PeerProcess {
    /// The process at the other end of a local connection that was just accepted.
    pub(crate) fn of(stream: &Stream) -> Self {
        let known = peer_process(stream).and_then(|pid| {
            // The process can end between these two calls and its number go to another, whose start
            // is then the one noted. The line read later is that other process's, which can say
            // "clear" for a sender that was not. That is accepted: the system closes the connection
            // of a process that ended, so only what it sent before that could pass, and nothing
            // says any more who its parents were.
            let started = inspect::link(pid)?.started;
            Ok(Self::Known { pid, started })
        });
        match known {
            Ok(known) => known,
            Err(error) if error.kind() == io::ErrorKind::Unsupported => Self::Unnamed,
            Err(error) => {
                // Most often a client that left at once, which is no failure of the engine's.
                if error.kind() != io::ErrorKind::NotFound {
                    log::failure("engine.peer_process_unread", &error);
                }
                Self::Unknown
            }
        }
    }
}

/// What the parents of a sender say.
#[derive(Debug, PartialEq, Eq)]
enum Line {
    /// No shared server stands between the sender and its pane, or above it when it is detached.
    Clear,
    /// The server that a harness shares between panes ran it.
    Shared(SharedBy),
    /// The process is no longer the one that connected, or its line changed each time it was read.
    Changed,
    /// The system does not let the line be read to its end, or did not name the sender. Reading
    /// it again gives the same.
    Hidden,
}

/// `agent.message`. The parents of a sender in a terminal pane are read first, off the Core lock.
/// An agent pane has a binding of its own that no environment carries on, and its adapter may
/// well run a server of its harness, so it is not asked.
pub(super) fn message(core: &mut Core, connection: &str, params: &Value) -> Result<Outcome> {
    let bound = core
        .clients
        .get(connection)
        .and_then(|client| Some((client.terminal_instance.clone()?, client.process)));
    let Some((terminal, process)) = bound else {
        return send(core, connection, params);
    };
    let (pid, started) = match process {
        PeerProcess::Known { pid, started } => (pid, started),
        PeerProcess::Unnamed => return send(core, connection, params),
        PeerProcess::Unknown => return Err(refusal(&Line::Hidden)),
    };
    let pane_process = core
        .panes
        .get(&terminal.pane_id)
        .and_then(|pane| pane.stored.pane.pid);
    let processes = core
        .hooks
        .processes()
        .unwrap_or_else(|| Arc::new(SystemProcesses));
    let (connection, params) = (connection.to_owned(), params.clone());
    Ok(Outcome::Offload(Offload::new(
        "Reading the sender's processes timed out",
        READ_TIMEOUT,
        move || Ok(read(processes.as_ref(), pid, started, pane_process)),
        move |core, line| {
            let line = line?;
            if line != Line::Clear {
                return Err(refusal(&line));
            }
            // The lock was released: the pane may run another process now, and the same request
            // may have been answered on another connection.
            require_current(&core.panes, &terminal)?;
            if let Some(result) =
                core.repeated_mutation(&connection, method::AGENT_MESSAGE, &params)?
            {
                return Ok(Outcome::Reply(result));
            }
            send(core, &connection, &params)
        },
    )))
}

fn send(core: &mut Core, connection: &str, params: &Value) -> Result<Outcome> {
    core.agent_peer_method(connection, method::AGENT_MESSAGE, params)
        .map(Outcome::Reply)
}

/// Why the message was not sent, and what the sender can do.
fn refusal(line: &Line) -> errors::Error {
    let server = match line {
        Line::Shared(server) => server,
        Line::Changed => {
            return errors::sender_unidentified(
                "The processes above this command changed while Soyeht read them, so it cannot \
                 tell which pane sends the message, and it sent nothing. Try again",
            );
        }
        Line::Clear | Line::Hidden => {
            return errors::sender_unidentified(
                "Soyeht cannot read the processes above this command on this computer, so it \
                 cannot tell which pane sends the message, and it sent nothing",
            );
        }
    };
    let (name, command) = (server.harness, &server.private_command);
    errors::sender_unidentified(format!(
        "This command was run by the background server that {name} shares between its panes, so \
         Soyeht cannot tell which pane sends the message, and it sent nothing. To send messages, \
         start {name} from the shell of a terminal pane with `{command}`"
    ))
}

/// Follows the parents of the process `pid`, which started at `started`, up to the process of its
/// pane. A line that changes while it is read is read again from the start.
fn read(processes: &dyn Processes, pid: u32, started: u64, pane_process: Option<u32>) -> Line {
    let mut last = Line::Changed;
    for _ in 0..TRIES {
        match follow(processes, pid, started, pane_process) {
            Ok(line) => return line,
            Err(line) => last = line,
        }
    }
    last
}

/// One reading of the line. The error is what the line is when it reads the same again.
fn follow(
    processes: &dyn Processes,
    sender: u32,
    started: u64,
    pane_process: Option<u32>,
) -> std::result::Result<Line, Line> {
    // A sender that has ended waits for no answer, and its number may be another process's.
    let mut link = match processes.link(sender) {
        Ok(link) if link.started == started => link,
        Ok(_) => return Ok(Line::Changed),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Line::Changed),
        // ignored: whatever the reason, the sender is refused and told so
        Err(_) => return Ok(Line::Hidden),
    };
    let mut pid = sender;
    for _ in 0..MAX_PARENTS {
        // The pane's own process holds the pane's own environment, and what started it is Soyeht.
        if Some(pid) == pane_process {
            return Ok(Line::Clear);
        }
        // The system's first process takes over what a parent that ended leaves behind.
        let Some(parent) = link.parent.filter(|parent| *parent > 1) else {
            return Ok(Line::Clear);
        };
        let above = processes.link(parent);
        let program = processes.program(parent);
        // Only a parent that is still the parent after it was read is the one that was read: its
        // number can have gone to another process.
        if !processes.link(pid).is_ok_and(|now| now == link) {
            return Err(Line::Changed);
        }
        let above = match above {
            Ok(above) => above,
            // A process of another user. The shared server is the person's own and starts its
            // commands itself.
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                return Ok(Line::Clear);
            }
            // It is still named as the parent: it is ending, or the system hides it (a `/proc`
            // that shows a user's own processes only).
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Err(Line::Hidden);
            }
            // ignored: whatever the reason, the sender is refused and told so
            Err(_) => return Ok(Line::Hidden),
        };
        let Ok(program) = program else {
            return Err(Line::Hidden);
        };
        if let Some(server) = terminal_foreground::shared_server(&program) {
            return Ok(Line::Shared(server));
        }
        (pid, link) = (parent, above);
    }
    Ok(Line::Hidden)
}

#[cfg(test)]
mod tests;
