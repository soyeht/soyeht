# Contract 22 · Remote machines

Status: v1, specified. Decisions: ADR 0178 (a window shows several engines), ADR 0179 (a Linux server is
reached through the person's SSH), ADR 0180 (a computer pairs with another computer's engine as a
device). What is built: the wire fields of section 6, their generated types and their vectors, and
the engine's side of them (it names its machine, answers about the logout, and keeps the kind of a
device). Nothing else of this contract is built yet; each section says which slice builds it, and
section 9 lists the slices.

One window shows the workspaces of the engine on this computer and of engines on other machines: a
Linux server with the GPUs, another Mac. The terminals and agents of a remote workspace run on that
machine, and keep running when the window closes or the laptop sleeps. This contract says how a client
reaches an engine that is not on its own computer, what it shows of it, and what it must not assume.

## 1. Words

- A **machine** is a computer that runs an engine. The engine names it in `welcome` (`machine`, section 6).
- A **route** is how one client reaches one engine. There are three: `local`, `ssh` and `paired`
  (section 3).
- The **local engine** is the one on the client's own computer, reached by the `local` route. Every
  other engine is a **remote engine**.

## 2. Rules that do not change

1. **Each engine owns what runs on it.** Workspaces, panes, files, tasks, the sign-in of each harness,
   usage, settings and processes belong to the engine of the machine they are on. Nothing is copied or
   kept in step between engines, and no engine knows that another exists.
2. **One connection per engine, and contract 08 on each.** A client that shows three machines holds
   three connections, each with its own handshake, snapshot, event cursor, replicas and reconnect. A
   remote engine is spoken to with the same methods and events as the local one: there is no "remote"
   method.
3. **An id belongs to its engine.** `workspaceId`, `paneId`, `streamId` and every other id are unique
   inside one engine and nowhere else. A client keeps the engine's id (`engineId` of `auth.challenge`)
   beside every id it holds, and never sends an id to an engine other than the one that made it.
   Nothing on the wire changes for this.
4. **A machine that cannot be reached stops nothing else.** Its workspaces stay in the window, marked
   as not reachable, and take no input; the other machines and the local engine go on. The client
   retries the route with the reconnect waits it already has (`reconnectDelayMs` to
   `reconnectCeilingMs` of `x-clientPolicy`).
5. **No new role and no new permission.** A client that arrives by the `ssh` route is the local human
   of that account (`human_local`); one that arrives by the `paired` route is a paired device
   (`human_device`). The role matrix of contract 08, section 2.4, is unchanged.
6. **The protocol only grows** (ADR 0161). An engine from before this contract is a valid remote engine
   and a client from before it is a valid client of a newer engine.

## 3. The routes

| Route | Who uses it | Transport | Proof of identity | Role |
|---|---|---|---|---|
| `local` | every client on the engine's own computer | the local endpoint of contract 08, section 2 | the same account | `human_local` |
| `ssh` | the Mac app and the Windows and Linux app | the system's `ssh`, which runs `soyeht connect` on the machine (section 4); the bytes are the frames of the local endpoint, unchanged | SSH's own: the person's key or agent, and the host key | `human_local` |
| `paired` | the Mac app and the Windows and Linux app, for another Mac; the phones and tablets, as today | the engine's WebSocket on the tailnet (contract 06) | the device token and the signed `hello` of contract 08, section 2.1, after the pairing of section 2.2 | `human_device` |

Which route a machine takes:

- **A Linux server** takes `ssh`. It has an SSH server, it often has no screen on which a pairing could
  be approved, and it needs no Tailscale for this route.
- **Another Mac** takes `paired`. On a Mac the engine tells the signed Soyeht app from every other
  program, and a client that arrived through `soyeht connect` is not the signed app: it could not trust
  a folder (`project.trust.set`, contract 18) nor decide a pairing. A paired device can trust a folder.
- **A Windows computer as the remote machine** is not part of this version: it pairs nothing
  (ADR 0162), and the `ssh` route to it is not checked.
- **A phone or a tablet** reaches a machine by `paired` only: it starts no `ssh`.

## 4. The `ssh` route

Built in slice F2 (the command) and slices F3 and F5 (the clients).

**The command.** `soyeht connect [--start]` is a command of the `soyeht` command line. It connects to
the engine's local endpoint of its own account and data directory (the Unix socket, or on Windows the
loopback endpoint and its proof, contract 08 section 2.5), then copies bytes both ways between that
connection and its standard input and output until either side closes. It adds nothing to the bytes
and reads none of them: the engine's `auth.challenge` is the first frame the client sees.

- Before the first byte of the connection it writes one line, the **greeting**: `soyeht-connect 1`
  and a line feed. A login may print text before a command runs, so the client reads and drops every
  line until the greeting, and gives up after `bridgePreambleBytes` (`x-limits`) with no greeting:
  what answered is not a bridge. After the greeting line every byte is a frame.
- With `--start`, when no engine answers at the endpoint, the command starts the supervisor and the
  engine the way the login service would (contract 13) and waits for the endpoint, within
  `serviceCommandMs`. Without it, or when the start fails, it exits with status 3 before any greeting.
- Its exit status is 0 when the connection ended, 3 when no engine answered, and 4 when the endpoint
  refused it (the Windows proof failed). It writes its failures to standard error as one structured
  log line with a kind, never to standard output.

**The client.** The client starts the `ssh` program of its system, never a library, so the person's
SSH configuration, keys, agent, jump hosts and host keys are the ones they already use. The target is
what the person would type after `ssh`: a `Host` of their configuration, or `user@host`, with an
optional port.

- The options are fixed: no terminal (`-T`), no question asked (`BatchMode=yes`), `ConnectTimeout` of
  `sshConnectMs`, `ServerAliveInterval` of `sshAliveMs` and `ServerAliveCountMax` of `sshAliveMisses`
  (`x-clientPolicy`). The remote command is `soyeht connect --start`, found on the search path of a
  login that is not interactive, else at `~/.local/bin/soyeht`.
- A target that needs a password, a code or an answer to a host-key question is not connected in
  this version. The client says so and shows the `ssh` command the person runs once in a terminal.
- What the client tells the person when a machine does not connect is one of: it needs a login; its
  host key is not known or has changed; Soyeht is not installed there; the engine there did not
  start; the engine there is of a version this app cannot speak to (`protocol_version_unsupported`);
  it cannot be reached. The words are `x-clientPolicy` texts added with the first client slice.
- On a Mac, an `ssh` that the app starts toward an address of the local network may make macOS ask
  once whether Soyeht may reach devices on the local network. Slice F5 finds out when it does and
  says so in the guide.

**Trust.** SSH is the login, the host check and the encryption. The route adds no secret and no
listener: the engine still accepts on its local endpoint only connections of its own account, and the
program that connects is `soyeht connect`, run by that account. Whoever can open a shell on the account
could already speak to the endpoint (the limitation recorded in contract 08, section 2, and ADR 0165);
the route makes that no wider.

## 5. The `paired` route for a computer

Built in slices F3 to F5. The engine already keeps the kind a device sends.

A computer pairs with a remote engine exactly as a phone does (contract 08, section 2.2): the remote
Mac opens the pairing window in its signed app and shows the link, the computer takes the link as
text, both show the comparison code, and the remote Mac allows it. The computer then holds one
credential per engine (the device key, the token and the engine's public key), in the place its system
keeps secrets, and signs every `hello` to that engine.

- The computer sends `deviceKind` in `pair.begin` (section 6). The engine keeps it with the device and
  repeats it in the pending request, in `device.pair_requested` and in the device (`kind`), so that
  the approval and the list of devices say "computer", "phone" or "tablet" beside the name. A device
  that sends none is shown by its name alone, as before.
- A paired computer is a full remote control, like a paired phone (contract 06). Two computers paired
  in both directions each control the other; the approval says that the device will be able to do
  everything the person can do at this computer.
- A client may hold credentials of several engines. Pairing with one more does not forget the others:
  the rule that a pairing replaces the computer a device controls (ADR 0129, rule 4) is the phone
  app's own, until the phones show several machines too (section 9).
- The engine's rules for who may open and approve a pairing are unchanged: the signed app on macOS,
  the person's code on Linux, nothing on Windows (ADR 0162, 0163, 0164).

## 6. What the wire gains

All optional, all in `contracts/protocol.json`, with vectors in `contracts/vectors/messages.json`.

| Field | Type | Meaning |
|---|---|---|
| `machine` of the `welcome` | `EngineMachine`: `name`, `system` (`macos`, `linux`, `windows`; open), and optionally `architecture` and `user` | the machine the engine runs on. An engine that sends none is named by the route the client used. `name` and `user` are held to `deviceNameBytes` |
| `engine.status.keepsRunningAfterLogout` | boolean | whether the engine and what it holds go on when the last session of its account ends. On Linux it is the lingering of the account. Absent while the engine has not found out, and where it has no answer |
| `pair.begin.deviceKind` | `DeviceKind`: `phone`, `tablet`, `computer` (open) | what kind of device asks to pair |
| `deviceKind` of a pending pairing request and of `device.pair_requested`, `kind` of a device | `DeviceKind` | the kind the device sent, repeated to the clients that approve and list devices |

`DeviceKind` is read by the engine in `pair.begin`, and the engine refuses a value it does not know,
like every value it reads. The three values are the whole list of protocol version 1, so a client
sends only these.

A client reads `keepsRunningAfterLogout` after it connects to a remote engine and when the machine is
added. When it is `false` the client says that the programs on that machine stop when the person logs
out of it, with the command that changes it there. The engine finds the answer out of the Core lock
(ADR 0079) and never blocks `engine.status` on it: it reads it when it starts and every minute after,
because an administrator can change it while the engine runs.

On Linux the engine answers only when a systemd user manager started it, as its login service does
(`soyeht_platform::session`): `true` when the account lingers, `false` when it does not. An engine
that a login session started by hand gives no answer, because what becomes of it at the logout is a
setting of that system this does not read. The engine reads its machine once, before it accepts a
connection, so the first `welcome` names it; a system whose user database does not answer within
two seconds leaves the machine unnamed for that run.

## 7. What a client must not assume of a remote engine

Built in slice F6, with a refusal in words wherever a feature cannot work.

1. **A path is a path on the engine's machine.** A folder for a new workspace is chosen in the tree the
   engine lists (`project.tree.list`), never in the file dialog of the client's system. A file link
   opens the engine's file in an editor pane, never the client's file manager.
2. **A file of the client reaches the engine as bytes.** A dropped or pasted file is sent as an
   attachment (contract 08, section 8), as a phone sends it; its path on the client is never sent.
3. **A web pane is drawn by the app on the engine's machine** (contract 11). A client asks a remote
   engine for no web pane in this version and says why.
4. **The sign-in of a harness happens on the engine's machine.** A remote server may have no browser;
   the client shows the address or the code the harness gives, and does not open the client's browser
   as if it were the server's.
5. **Voice, the avatar's drawing and dictation run in the client** (contract 20). Only text crosses.
6. **Usage, readiness, settings and skills are per engine.** A client shows them for the machine in
   view and does not add them across machines.
7. **Two engines may differ in version.** A client reads each engine's `welcome` and offers on each
   machine what that engine offers (`capabilities`).

## 8. Latency

The route adds the round trip of the network to every key. There is no local echo in this version.
The target, measured by slice F7 on a wired network, the tailnet with a direct path and the tailnet
through a relay: the 95th percentile from a key to its echo is at most the same percentile on the
machine itself, plus one round trip, plus 5 ms; a client reconnects within 3 s of the network coming
back. A client subscribes only to the streams of the panes it shows (ADR 0172), so the traffic follows
the window and not the number of panes on the machine.

A key gets two small frames back, its answer and its echo. On the `paired` route the engine must send
each at once: a connection it accepts from the network is set to no-delay, as the local loopback
endpoint already is. It was not when this contract was written (the measurements of ADR 0179); the
change that sets it is the engine's own, apart from these slices.

## 9. Slices

| # | Slice | Proves |
|---|---|---|
| F1 | this contract, the three decisions, the wire fields of section 6 and their vectors | an older client and a newer engine, and the reverse, still agree |
| F2 | `soyeht connect`, a package of the engine programs for a server without a screen, the lingering answer and its warning, the engine's `machine` | a clean Linux server goes from nothing to an engine that survives the logout, with no screen |
| F3 | the Rust client: routes, saved machines and one engine handle per machine | two engines in one session, with separate reconnects and no id of one sent to the other |
| F4 | the Windows and Linux window: adding a machine, machines in the workspace list, the remote folder tree | one window with local and remote workspaces |
| F5 | the shared Swift client and the Mac app: the same, and the Mac as a paired device | the Mac shows a Linux server and another Mac beside its own workspaces |
| F6 | section 7, feature by feature | an acceptance list run from a Mac to Linux and from Linux to a Mac |
| F7 | the measurements of section 8, sleep and wake, a lost network, an engine restart, two versions | the numbers, in a dated report |

After these: approving a pairing on a Linux server without a screen (`soyeht` at the terminal, under
the rule of ADR 0164); copying the server package from the client; the phones and tablets with several
machines; `agent.message` and helper agents across engines.

## 10. Outside this version

A relay for machines that share no network with the client; a password or a code typed into the app
for SSH; moving a running pane from one machine to another; local echo; a Windows computer as the
remote machine.
