# ADR 0178: A window shows several engines, and the client keeps the engine with every id

- Status: proposed, and being built by slices (contract 22, section 9). The owner decided on
  2026-12-09 that working on other machines from one window is required for 0.1.0. Slice F1 (this
  change) is the contract and the wire fields; no client holds two engines yet.
- Date: 2026-12-09
- Builds on contract 08 (one contract for every client), ADR 0146 (the shared client keeps each
  domain in a replica and the engine client owns the wire), ADR 0161 (the protocol only grows),
  ADR 0172 (the window follows what it shows of a pane). With ADR 0179 (the route to a Linux server)
  and ADR 0180 (a computer as a paired device).

## Context

The person works on more than one machine: a laptop, a Linux server with the GPUs, a second Mac. The
agents and terminals they care about run on all of them, and today each machine is its own island:

- the Mac app and the Windows and Linux app dial the local endpoint of their own computer and nothing
  else (`transport::connect` of `soyeht-client` takes a socket path; ADR 0134 calls that client
  "local-only");
- a phone or a tablet holds the credential of one computer, and pairing with another forgets the
  first (ADR 0129, rule 4);
- every client holds one connection, one snapshot and one set of replicas, and an id (`workspaceId`,
  `paneId`) means "of the engine I am connected to".

What a remote client needs from the engine is already there. A paired device has the full powers of
the person at the computer (contract 08, section 2.4), and files, the editor, the project tree, tasks
and terminals are all the engine's, reached through the protocol. The gap is in the clients.

## Options

1. **The client holds one connection per engine and shows them together.** Each engine keeps its own
   state and cursor; the window is where they meet.
2. **The local engine is a hub.** It connects to the other engines and serves their workspaces to its
   own clients, so a client keeps one connection. Every client would get every machine at once, the
   phone included, and an agent could message an agent on another machine through the engine it
   already talks to. But the hub would have to merge several durable event sequences into the one a
   client resumes from (contract 08, section 3), keep that merge across its own restarts, proxy every
   method, stream and attachment, and decide what a snapshot is while one of the machines is away. That
   is new state in the Core and the store, on the path every key takes, and a laptop that sleeps would
   take the view of the server with it for every other client.
3. **A window per machine.** No change to the clients' state, and no single list of the agents that
   need the person, which is the reason to have one app.

## Decision

**Option 1.** A client is a set of engines; each engine is whole and separate behind its own
connection.

- **One handle per engine.** In the Rust client it is the `Engine` handle of `soyeht-client`, which is
  already a supervisor thread, a worker and a reconnect of its own; a session holds a list of them. In
  Swift it is one `EngineClient` per engine, with its replicas. The set is one observable object,
  created once where the app creates its other environment objects (`SoyehtMacApp.swift`,
  `check_mac_environment.py`), and the views of a workspace read the client of that workspace's engine
  from their environment, so a view written for one engine does not learn that there are several.
- **The machine goes with the id.** Every id a client keeps (a selected pane, a draft, a scroll
  position, a notification's target, a saved window layout) is kept with the saved machine it came
  from, which is the client's own record and not the `engineId` the other side sends. A request is
  sent on the connection of the machine that made its ids and on no other. The wire does not change:
  an engine never sees another engine's id.
- **An engine id is checked, not trusted.** It is recorded at the first connection of a saved
  machine. A later connection that answers with another id shows the machine as changed and reuses
  nothing until the person confirms; one that answers with the id of the local engine or of another
  saved machine is refused, because two routes into one engine would carry two roles into one view
  (contract 22, section 3).
- **The machines a client shows are the client's own.** The list of remote machines, with the route to
  each and, for a paired one, its credential, is kept on the device: a file only the account can read
  on Windows and Linux, the Keychain on Apple systems. It is not an engine setting, because it is the
  list of engines itself, and because a credential to one machine must not be handed to another.
- **The local engine is always there and always first.** It is not in the list and cannot be removed.
  A window with no remote machine looks and works as it does today.
- **What is shown across machines:** the workspace list, grouped by machine; the agents that wait for
  the person; the system notification of an agent that needs them (ADR 0103), which names the machine.
  What is shown for one machine at a time: usage, readiness, settings, skills, devices, the task list
  of a workspace.
- **A machine that is away** keeps its place, with its workspaces as the client last knew them, marked
  as not reachable. Nothing is sent to it; what the person had typed for one of its panes is kept as
  a draft is, and it is retried with the client's reconnect waits. The others do not wait for it.
  After the app starts again an unreachable machine is its saved name alone: the client keeps no
  copy of another machine's state on disk.
- **A remote engine is shown, not obeyed.** It may be another person's machine. The client draws no
  web view, opens no address, file or program and reads no file of its own computer on a remote
  engine's word, and it offers itself as web host to its local engine only (contract 22, section 7).
- **Order of connection.** The local engine connects first and the window opens on it; the remote
  machines connect after, each on its own, and none of them delays the first frame.

## Consequences

- The clients change more than the engine does. Slices F3, F4 and F5 of contract 22 are this decision.
- A pane does not move between machines by itself (contract 26 and ADR 0187 move one, carried by the
  client that holds both engines), and an agent on one machine does not see an agent on another:
  `agent.list` and `agent.message` stay inside an engine, and so does delegation (ADR 0148). Messages
  across engines are a later decision, which may bring back a narrow part of option 2 (two engines
  that pass messages, not one that serves the other's state).
- Each remote machine costs the client a snapshot and a set of replicas. ADR 0172 already keeps the
  cost with what the window shows; a machine whose workspaces are not on screen costs its outline.
- Two engines of different versions are in one window. Each is read through its own `welcome`
  (`protocolVersion`, `capabilities`), and a feature a machine's engine does not offer is absent for
  that machine only.
- The phone and the tablet keep one computer until their own slice (contract 22, section 9).
