# ADR 0223: The engine reads the parents of a process that sends a message

- Status: accepted and built for macOS and Linux (`engine/soyeht-engine/src/agents/sender_line.rs`,
  `engine/soyeht-engine/src/terminal_foreground/shared_server.rs`). Not on Windows (below)
- Date: 2026-12-23
- Builds on ADR 0165 (the binding of a terminal pane), ADR 0079 (nothing blocks under the Core lock), ADR 0086
  (system calls live in `soyeht-platform`), contract 08 and contract 29, H6.

## Context

A program in a terminal pane says which pane it is with the binding in its environment (ADR 0165). The engine accepts
any binding that is good, and until now it asked nothing else.

Codex keeps **one background server for every pane it runs in**. The first `codex` starts it, it keeps the environment
of that pane, and it is what runs the commands of all the others. Measured on Linux with Codex 0.179.0:

- a command in a second pane had the **first** pane's binding, 24 of 24 and 23 of 23 in two rounds, and still had it
  after that pane was closed;
- the direct parent of each such command was the server, 92 of 92;
- the server outlived every `codex`, 23 of 23, so the pane that started it need not run one any more;
- with `codex --no-daemon` each command had its own pane's binding and the pane's own `codex` as its parent, 6 of 6.

So `soyeht message` from such a command would arrive under the name of another pane, and an answer would go there. That
follows from the binding; no message was sent that way in the measurement.

## Decision

1. **The engine reads the line of parents of a sender** before it accepts `agent.message` from a terminal pane's
   binding. When the line holds the shared server of a known harness, the message is refused with
   `sender_unidentified`, nothing is stored, and the text says how to start the harness so that it can send. A message
   is never delivered under a name the engine has reason to doubt, and it is not delivered with no name either.
2. **All the parents count**, not only the direct one: a command runs below a shell, a script or a `make`. The line is
   followed from the sender up to the process of the pane the binding names, that one included, or, for a program that
   detached, up to the system's first process or a process that the system keeps to another user (macOS). What stands above the pane's own process
   is not asked: that is Soyeht, which may itself have been started from such a harness.
3. **What a shared server looks like is data of the harness table** (`terminal_foreground/harnesses.rs`): the
   subcommand, the option that says where it listens, and the kinds of address that others can reach. A server with a
   private channel (`stdio://`, its default) belongs to the one program that started it and carries that program's
   environment, so it is not one.
4. **Soyeht starts that harness without the server**, when the installed release is known to have the option
   (`--no-daemon`, from 0.156.0, read in the public source of the releases around it). The release is told as contract
   05 tells a version, or by the folder that the harness's own installer names after it (read in the installer). When
   it is not known, the option is left out: an earlier release refuses an option it does not know, and the pane would
   not start at all. Such a pane can then be refused as in point 1.
5. **The process is the kernel's word.** The local socket names the process that connected (`SO_PEERCRED`,
   `LOCAL_PEERPID`), and the engine notes it with its start time when it accepts the connection. The line is read when
   the message is sent, off the Core lock, by system calls and `/proc` alone: no command is run.
6. **When the line cannot be read, the message is refused** with the same kind. The text says to try again when that can
   help: the sender is gone, its number now names a process that started at another time, or the line kept changing. When
   the system does not show a parent, or did not name the sender, it says that instead. A line that changes while it
   is read (a parent ends) is read again, three times at most. After each parent the engine checks that it is still
   the parent, so a number that went to another process is never taken for it.
7. **A sender whose parent ended before the check is accepted.** The system gives such a process a new parent and
   keeps no trace of the old one. It looks the same as a program that detached on purpose (`nohup`, `setsid`, `tmux`),
   and those may send. A command that the shared server runs in the background, whose shell ends at once, can pass this
   way under the wrong name.
8. **Agent panes are not asked.** Their binding is given to one tool server and not to a shell, and the adapter of an
   agent pane may well keep a server of its harness above it.

**This is a guard against mistakes, not against attacks.** Every program of a pane holds the pane's binding (contract
08), and one that wants to hide its parents only has to detach. Nothing is granted for passing the check.

## The boundary

The engine reads what processes of the person's own user run: their arguments and their parents, for the sender of a
message and what stands above it, at the moment of a message. It keeps, logs and shows none of it. Before this ADR it
learned programs from the supervisor only, for the panes the supervisor holds; the line of a sender leaves those, which
is why the engine reads it itself. The calls are in `soyeht_platform::process::inspect` (`link`, `program`) and
`soyeht_platform::local::asynchronous` (`peer_process`), with one shape on every system.

## Not on Windows

The engine's local endpoint there is a loopback connection, which names no process (`peer_process` is `Unsupported`), so
nothing is read and **the message is accepted as before**. To refuse all of them would take the message tools from the
harnesses that Soyeht starts there, which are not known to have the fault. What would do it is the program that sends
(`soyeht message` and `soyeht-mcp`), reading its own parents and saying what it found. It is not built: it needs a
field of the wire, and the parents of a process that is in no pane's job are not read on Windows today. Point 4 applies
there too.

## Considered

- **Only the direct parent.** Every measured command had the server there, but a script of the person's puts a shell in
  between.
- **Accept only a sender that stands below its pane's own process.** It would close point 7, and it would refuse every
  program that detached, which can send today. It is the next step if the wrong name is seen to come that way.
- **Deliver with no name.** The recipient could not answer, and could not tell who asks it to do something.
- **Take the server's variable away.** Its environment belongs to the harness, and nothing of Soyeht runs there.
- **Read the parents when the connection opens.** It would make the moment of point 7 shorter by the few milliseconds
  between the two, for every connection of every client, most of which never send a message.

## Consequences

- The person who types `codex` in a shell gets a refusal that names the option, instead of a message under the name of
  another pane.
- By reading 0.179.0, a `codex` that is given `-c` overrides, as Soyeht gives it on macOS and Linux, does not use the
  shared server anyway. The option says it plainly, and does not depend on that rule staying as it is.
- `agent.list` and the hook calls of the rendered view (contract 28) take the same binding and are not checked. A list
  from such a command shows the first pane's workspace first. A hook that such a server ran would tell the session of
  the wrong pane; that was not looked for.
- Another harness that shares a server is one more entry in the table.

## Not measured

The refusal with the real harness on any system (the tests use a stand-in for its server); macOS and Windows; a release
of the harness other than 0.179.0.
