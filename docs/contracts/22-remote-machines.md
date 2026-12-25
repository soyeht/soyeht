# Contract 22 · Remote machines

Status: v1, specified. Decisions: ADR 0178 (a window shows several engines), ADR 0179 (a Linux server is
reached through the person's SSH), ADR 0180 (a computer pairs with another computer's engine as a
device). What is built: the wire fields of section 6, their generated types and their vectors, the
values of the route in `x-clientPolicy` (`remote`, and the `machine…` texts), the vector files
`contracts/vectors/ssh-route.json` and the `wake` rule of `reconnect.json`, the engine's side of
the wire fields (it names its machine, answers about the logout, and keeps the kind of a device),
the bridge of section 4.1, `soyeht connect`, the archive of the engine programs for a server
(`docs/server.md`) and, in the Rust client, the `ssh` route of
section 4 (`soyeht_client::machines`: the target, the arguments, the greeting, the reason of every
end, and `Engine::start_ssh`), the `wake` rule (`Engine::wake`), the check of which engine answered
before anything is said to it, and the set of engines of a session (`machines::Set`: the local
engine, the saved machines kept in a file only the account reads, one handle each, `web_host` on
the local one only; removing a paired machine first revokes this computer's device there) and the
refusal of `web.command` on a connection that hosts no web view (section 7). The shared Swift client
holds the rules of the `ssh` route (`SSHTarget`, `BridgeGreetingReader`, `RouteOutcome`,
`ReconnectBackoff.wake`), each passing its vector, and `EngineClient` connects through it: `ssh` is
started by `SSHProcessLauncher`, the one place the client starts a program, which exists on macOS
only; the client sends `web_host` on the local route only, refuses a `web.command` of any other
engine, sends nothing but the handshake to an engine id it may not use, and dials a waiting route at
once when the system wakes. `MachineRegistry` holds the saved machines (`SavedMachine`, kept by a
`MachineStore`) and one engine handle for each, beside the local engine: it records the first engine
id of a machine, asks about a changed one (`confirmChange`), refuses a second route into one engine,
and shows a name an engine sent without what hides text. The Mac shows one engine at a time: a
switcher beside the workspace tabs lists this Mac and each saved machine with its state, and
choosing one swaps the window to that engine, with its own drafts and its own avatars, of which
this computer keeps no small face (that is kept for the local engine only). A
machine that is not reachable, needs the person, or answered as another engine says so in a strip
over the window with the command to run, `Try again` and `Remove`; a machine reached by `ssh` has no
pairing and draws no web page, and a link to `localhost` on a remote machine is never opened on this
computer. The paired route is built in the shared client and on the
Mac: `PairingSession` says what the device is (`deviceKind`: a computer on the Mac, a phone or a tablet
on the phones), the credential of each paired machine is kept under the machine's id in the Keychain
(`MachineVault`), `MachineRegistry.addPaired` pairs and saves the machine (it checks the engine id
before the pairing and again after it, as section 5 says of `Set`), and removing it asks the
engine to revoke this computer's own device (`device.revoke`) and treats a disconnect after the
request as a reply when a new dial is refused as `unauthorized`; only a real failure says
`machineRemoveStillListed`. The approval and the list of devices on the Mac say the kind of the
device and that it will control everything. The states of a paired machine are the cases of
`paired-route.json` (`PairedRouteEnd`: the reason of every way a connection ends, and `no_tailnet`
for a failed dial to a tailnet address when this computer's way to it starts from none); a saved
access that names no address is `revoked`. Which links of a remote machine's text open on this
computer is `own-address.json` (`MachineAddress`, asked by `openSystemLink` on the Mac and the phones).
The avatar packages kept on this computer are the local engine's only, and a remote engine's
avatars neither prune nor fetch. A removal dials again twice at most. Nothing else of this
contract is built yet; each section says which slice builds it, and section 9 lists the slices.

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
- A **saved machine** is the client's own record of a remote machine: an id the client makes when the
  person adds it, the route, what the route needs (the target of `ssh`, or the paired credential), the
  name the person sees, and the engine id it answered with the first time (section 3).

## 2. Rules that do not change

1. **Each engine owns what runs on it.** Workspaces, panes, files, tasks, the sign-in of each harness,
   usage, settings and processes belong to the engine of the machine they are on. Nothing is copied or
   kept in step between engines, and no engine knows that another exists.
2. **One connection per engine, and contract 08 on each.** A client that shows three machines holds
   three connections, each with its own handshake, snapshot, event cursor, replicas and reconnect. A
   remote engine is spoken to with the same methods and events as the local one: there is no "remote"
   method.
3. **An id belongs to the machine it came from.** `workspaceId`, `paneId`, `streamId` and every other
   id are unique inside one engine and nowhere else. A client keeps the saved machine (its own
   record, never an id the other side claims) beside every id it holds, and sends an id only on the
   connection of the machine that made it. Nothing on the wire changes for this.
4. **A machine that cannot be reached stops nothing else.** Its workspaces stay in the window as the
   client last knew them, marked as not reachable, and take no input; the other machines and the
   local engine go on. What the person had typed and not sent for one of its panes is kept, as a
   draft is kept for a local pane, and is sent only by the person when the machine is back. After
   the app starts again, a machine that cannot be reached is shown by its saved name with no
   workspaces: the client keeps no copy of another machine's state on disk.
5. **No new role and no new permission.** A client that arrives by the `ssh` route is the local human
   of that account (`human_local`); one that arrives by the `paired` route is a paired device
   (`human_device`). The role matrix of contract 08, section 2.4, is unchanged.
6. **The protocol only grows** (ADR 0161). An engine from before this contract is a valid remote engine
   and a client from before it is a valid client of a newer engine.
7. **A remote engine is another machine's program.** What it sends is shown; it is never obeyed on the
   client's own computer (section 7).

## 3. The routes

| Route | Who uses it | Transport | Proof of identity | Role |
|---|---|---|---|---|
| `local` | every client on the engine's own computer | the local endpoint of contract 08, section 2 | the same account | `human_local` |
| `ssh` | the Mac app and the Windows and Linux app | the system's `ssh`, which runs `soyeht connect` on the machine (section 4); the bytes are the frames of the local endpoint, unchanged | SSH's own: the person's key or agent, and the host key | `human_local` |
| `paired` | the Mac app and the Windows and Linux app, for another Mac or a Linux computer with a screen; the phones and tablets, as today | the engine's WebSocket on the tailnet (contract 06) | the device token and the signed `hello` of contract 08, section 2.1, after the pairing of section 2.2 | `human_device` |

Which route a machine takes:

- **A Linux server** takes `ssh`. It has an SSH server, it often has no screen on which a pairing could
  be approved, and it needs no Tailscale for this route.
- **Another Mac** takes `paired`, and the app offers that route first for a Mac. On a Mac the engine
  tells the signed Soyeht app from every other program, and a client that arrived through
  `soyeht connect` is not the signed app.
- **A Mac reached by `ssh`** works, as the unsigned local program it is there: the engine refuses it
  what only the signed app may do (trusting a folder, `project.trust.set` of contract 18; opening or
  deciding a pairing, `device.pair.start` and `device.pair.decide`; revoking a device,
  `device.revoke`; `pane.experiment.*`). The client shows such a refusal with `machineSignedAppOnly`
  and does not ask again.
- **A Linux computer with a screen** takes either: `ssh`, or `paired` when the person approves at that
  computer with the code (ADR 0164).
- **A Windows computer as the remote machine** is not part of this version. It pairs nothing
  (ADR 0162), and the `ssh` route to it is not offered: the remote command of section 4 is a POSIX
  shell's. `soyeht connect` exists there like every command of `soyeht`, and nothing dials it.
- **A phone or a tablet** reaches a machine by `paired` only. The iPhone and iPad app holds no code
  that starts a program: the code of the `ssh` route is compiled for macOS, Windows and Linux only.
- **A pairing is not offered over `ssh`.** A client on the `ssh` route is the local human of a Linux
  engine, which lets the local human open a pairing window and approve with the person's code. The
  code of ADR 0164 is meant to be typed at the machine, so in this version the client shows no pairing
  sheet for a machine it reached by `ssh`; whether a window on another computer may stand for the
  machine's own is a later decision (section 9). The same goes for the devices the machine has: the
  Windows and Linux app lists them, with when and from which node each was added, and over `ssh` it
  offers to revoke none. The notice of the devices added is not shown there at all: the engine keeps
  it, undismissed, for the machine's own window. Who pairs and who is revoked is decided at the
  machine, whether its engine would refuse the request (a Mac) or accept it (Linux).
- **A machine with no window of its own**, such as a Linux server reached by `ssh` only. `soyeht device
  list` names its paired devices, with when and from which node each was added, and `soyeht device
  revoke ID` revokes one (contract 08, section 2.2), typed on the machine itself or in a shell over
  `ssh`, which is the machine's own account. The notice of the devices added still has no place there,
  and the machine pairs no new device, since no window there can approve one.

### The identity of a remote engine

- **A saved machine is keyed by the client's own record.** Everything the client keeps for a machine
  (the credential of a paired route, drafts, selections, the layout of a window, replicas) is kept
  under the id of the saved machine. The `engineId` of `auth.challenge` is what the other side says;
  it is never the key of anything, and a paired credential is looked up by the saved machine and
  never by a claimed id.
- **On the `paired` route the engine proves itself** (`engineProof`, contract 08 section 2.1) with the
  key the pairing link named. **On the `ssh` route the engine id is a claim**: what is proved is the
  host, by SSH's host key, and the account.
- **The id is recorded at the first connection and checked at every later one.** When a saved machine
  answers with another id (Soyeht was set up again there, its data was removed, or another machine
  answers at that address), the client shows the machine as changed (`machineEngineChanged`), sends
  nothing but the handshake, and reuses nothing it kept for the old id, until the person confirms
  (`machineEngineChangedConfirm`). Confirming records the new id and drops what was kept for the old
  one. On the `paired` route a changed engine fails its proof first (section 5).
- **A move is given the machines whose engine the client has recorded** (contract 26, section 10.2):
  the id above, the name, the engine handle, and the `capabilities` of the last snapshot, which are
  dropped with the old engine when the person confirms a changed one. A machine that is away keeps
  them, so a move that is open on it can still be decided.
- **Two saved machines are never one engine.** When a machine answers with the id of the local engine
  or of another saved machine, the client closes that connection and shows `machineSameEngine`. It is
  refused, not merged: two routes into one engine carry two roles, and state kept for one would be
  sent on the other. The person removes one of the two. When one of the two connections is by
  `ssh`, that is always the one closed, whichever came first: the local engine is the client's own
  and a paired engine proved itself, while an `ssh` route only claims its id. Of two `ssh` routes
  the later is closed. The local engine's connection is never the one closed: a paired machine that
  turns out to be it gives way too.

## 4. The `ssh` route

The command is built (`soyeht_cli::bridge`); the clients are slices F3 and F5. Every client passes
`contracts/vectors/ssh-route.json`, which holds the cases of this section: targets and the texts
that are none, the arguments for each target, where the greeting is, and what each end of a route
means. The values are `x-clientPolicy.remote`.

### 4.1 The bridge

`soyeht connect [--start]` is a command of the `soyeht` command line. It connects to the engine's
local endpoint of its own account (the Unix socket, or on Windows the loopback endpoint and its
proof, contract 08 section 2.5), then copies bytes both ways between that connection and its
standard input and output until either side closes.

- **It names no profile.** `soyeht` reaches the engine of the profile it was built for, which is the
  production profile in a released package. The client's own profile is not sent.
- **It checks who is on the other end.** Where the system can say it (a Unix socket), the bridge
  checks that the engine's socket was bound by the same account before it sends a byte, and ends
  with status 4 when it was not. It reads at most one terminal frame's worth at a time and writes
  each read in one call, so the bridge adds no cut of its own; a client reassembles frames from the
  stream as it does on the socket.
- **It adds nothing and keeps nothing.** It parses no frame and holds no data beyond the read it is
  copying: when one side stops reading, it stops reading the other, and when either side ends, it
  ends. The engine's `auth.challenge` is the first frame the client sees.
- **The greeting.** Before the first byte of the connection it writes a line feed, the text
  `bridgeGreeting` (`soyeht-connect 1`) and a line feed, and nothing else, ever, on standard output.
  The line feed before it puts the greeting on a line of its own even after a login that left a line
  unfinished.
- **`--start`.** When no engine answers at the endpoint, the command runs what `soyeht service start`
  runs (contract 13), once, holding the start lock of ADR 0102 so that a window on that machine and a
  bridge do not both start it. `bridgeStartMs` bounds all of it: the lock, the service manager's
  command and the wait for the endpoint together, counted from when the engine did not answer. A
  bridge that finds the lock held asks the service manager nothing and waits for what the holder
  starts. It starts nothing itself: the service manager starts the programs, so they inherit none
  of the bridge's streams. The services are asked to start only when both are registered: a machine
  with one registered and the other not is not registered (status 5), and nothing is started on
  it. Without `--start` it starts nothing.
- **Its exit status** says why it ended:

  | Status | When |
  |---|---|
  | 0 | the connection ended, on either side, after the greeting |
  | 1 | a failure the bridge names only by the kind on its log line, the only line of that run (a data directory that is not the app's has the kind `data_directory`); a `soyeht` from before this command answers this way too |
  | 3 | no engine answered, and `--start` was not given |
  | 4 | the endpoint is there and refused this program (the permissions of the socket, a socket another account bound, or the Windows proof) |
  | 5 | `--start`: the login services are not registered on this machine |
  | 6 | `--start`: the service manager refused, or no engine answered within `bridgeStartMs` |

  A status other than 0 comes before any greeting. The bridge writes its failure to standard error
  as a structured log line with a kind, never to standard output; for status 1 that is the only line,
  and a refused start (status 6) first says the kind of the service failure on a line of its own.

### 4.2 The target

The target is the text the person types to add a machine, and what the saved machine holds:

```
target = [ user "@" ] host [ ":" port ]
user   = 1 to 64 of letters, digits, "." "_" "-", not starting with "-"
host   = a name: 1 to 253 of letters, digits, "." "-" "_", starting with a letter or a digit
       | "[" an IPv6 address, with an optional "%" and zone "]"
port   = 1 to 65535, in digits
```

A host may be a `Host` of the person's SSH configuration. A text with a blank, a control character,
a character that hides text, or anything else outside the grammar is not a target and never reaches
`ssh`. The `ssh://` form is not taken in this version.

### 4.3 The arguments

The client starts the `ssh` program of its system, never a library, so the person's SSH
configuration, keys, agent, jump hosts and host keys are the ones they already use.

- **Which `ssh`.** On macOS `/usr/bin/ssh`. On Windows `System32\OpenSSH\ssh.exe` in the system directory (`SystemRoot`, an absolute path; a
  machine without that program ends the route as `ssh_unusable`). On Linux the first `ssh` that is an executable file in a directory of the search
  path, taking only directories with an absolute path, so never the current directory. The program
  is started directly, with an argument list, and no shell on the client reads the target.
- **The arguments**, in this order, with nothing else:

  ```
  -T -e none
  -o IgnoreUnknown=SessionType,StdinNull,ForkAfterAuthentication
  -o BatchMode=yes -o RemoteCommand=none
  -o SessionType=default -o StdinNull=no -o ForkAfterAuthentication=no
  -o ControlPath=none -o ClearAllForwardings=yes
  -o ForwardAgent=no -o ForwardX11=no -o PermitLocalCommand=no -o LogLevel=ERROR
  -o ConnectTimeout=<sshConnectSeconds>
  -o ServerAliveInterval=<sshAliveSeconds> -o ServerAliveCountMax=<sshAliveMisses>
  [-p <port>]
  -- [<user>@]<host>
  <bridgeCommand>
  ```

  The host of a bracketed address goes without its brackets. `--` ends the options, so the target is
  never read as one. The timings are whole seconds in the policy because `ssh` takes whole seconds.

- **Why each option is fixed.** The route is a byte stream that asks nothing, so nothing in the
  person's configuration may change what runs or what the stream carries:

  | Option | Without it |
  |---|---|
  | `-T`, `-e none` | a terminal on the remote side, or an escape character, would change bytes of a frame |
  | `BatchMode=yes` | `ssh` would wait for an answer nobody can give |
  | `RemoteCommand=none` | a `RemoteCommand` of the configuration would run in place of the bridge |
  | `SessionType=default`, `StdinNull=no`, `ForkAfterAuthentication=no` | a configuration could ask for no command at all, close the route's input, or put `ssh` in the background: a route with no greeting, or one that ends at once and is dialled again for ever |
  | `IgnoreUnknown=…`, first | an `ssh` from before those three options would end on them; told first to skip what it does not know, it skips them and no configuration of that `ssh` can set them either |
  | `ControlPath=none` | the route would ride a shared connection that another `ssh` opened with its own terminal and forwardings, and that outlives the client |
  | `ClearAllForwardings=yes` | forwardings of the configuration would open ports for the life of the route, and one that fails would end it |
  | `ForwardAgent=no`, `ForwardX11=no` | the machine would hold the person's agent or display for the life of the route; the bridge needs neither |
  | `PermitLocalCommand=no` | a `LocalCommand` of the configuration would run on the client at every connection |
  | `LogLevel=ERROR` | notices on standard error would be read as the reason of an end (section 4.5) |
  | `ConnectTimeout`, `ServerAlive…` | a machine that does not answer would hold the route open without end |

- **What stays the person's.** `HostName`, `User`, `Port`, `IdentityFile`, the agent, certificates,
  `ProxyJump` and `ProxyCommand`, `HostKeyAlias`, `StrictHostKeyChecking` and the known hosts files,
  `Compression`: they are how the person reaches and trusts the machine, which is the reason to use
  their `ssh`. The route needs OpenSSH 7.6 or later on the client, for `RemoteCommand`. The
  arguments are checked on the `ssh` of macOS and of Linux; the `ssh` of Windows is checked on a Windows machine
  by hand until the client has a test there.
- **The remote command** is the one text `bridgeCommand`:

  ```
  exec sh -c 'PATH="$PATH:$HOME/.local/bin" exec soyeht connect --start'
  ```

  `exec sh -c` makes it one command for every login shell that knows `exec` and single quotes. It
  finds `soyeht` on the search path of a login that is not interactive, else in `~/.local/bin`,
  where the package for a server puts it.

### 4.4 Reading the greeting

The client reads standard output in lines until the greeting. A line is the bytes up to a line feed;
a carriage return just before it is not part of the line.

- A line equal to `bridgeGreeting` is the greeting: every byte after its line feed is a frame.
- A line that is `soyeht-connect ` and a number other than 1, written as the bridge writes a
  number (digits, with no leading zero), is a bridge of a later version: the client ends the route
  with the reason `version` (`machineVersion`). `soyeht-connect 01` is a line of the login.
- Every other line is what a login printed, and is dropped.
- The preamble is what comes before the greeting line: the lines dropped, each with its line feed,
  and a line still unfinished once it is longer than the greeting can be. A preamble of more than
  `bridgePreambleBytes` (`caps`) is not a bridge: `not_soyeht`. One of exactly that many bytes is
  still a preamble.
- No greeting within `bridgeGreetingMs` of starting `ssh` ends the route as `unreachable`. That time
  holds the connection, the sign-in and the wait of `--start`.

### 4.5 How a route ends, and what the client does

One reason for every end, from when it ended, the exit status of `ssh` (which is the remote
command's when `ssh` itself worked) and what `ssh` wrote to standard error. The rows are tried
from the top and the first that matches wins:

| When | Status | Standard error holds | Reason | Shown as |
|---|---|---|---|---|
| `ssh` is missing or could not start | | | `ssh_unusable` | `machineSshUnusable` |
| after the greeting | any, or the client ended it | | `ended` | the machine as not reachable |
| before | 127, 126 | | `not_installed` | `machineNotInstalled` |
| before | 5 | | `not_registered` | `machineNotRegistered`, `machineNotRegisteredCommand` |
| before | 6, 3 | | `not_started` | `machineNotStarted` |
| before | 4 | | `refused` | `machineRefused` |
| before | 1 | | `failed` | `machineFailed`, and the kind of the bridge's log line when it wrote one |
| before | 255 | `Bad configuration option`, or `Bad owner or permissions` | `ssh_unusable` | `machineSshUnusable` |
| before | 255 | `Host key verification failed`, or `REMOTE HOST IDENTIFICATION HAS CHANGED` | `host_key` | `machineHostKey`, and the command of the target |
| before | 255 | `Permission denied`, or `Too many authentication failures` | `needs_login` | `machineNeedsLogin`, and the command of the target |
| before | 255, or the client ended it | anything else | `unreachable` | `machineUnreachable` |
| before | any other | | `not_soyeht` | `machineNotSoyeht` |

A changed host key comes before a refused sign-in on purpose: `ssh` turns password sign-in off when
a host key has changed, so both lines are there and the key is the cause.

**The command of the target** is what the person runs once in a terminal: `ssh`, then `-p` and the
port when the target has one, then the user and `@` when it has one, then the host. The port is an
option there too: `ssh ana@gpu-box:2222` would name a host that does not exist.

**Standard error is read for the whole life of the route**, so that an `ssh` with much to say
never stops on a full pipe. Before the greeting the client keeps the first `bridgeStderrBytes`
(`caps`) of it for the table above and drops the rest; after the greeting it keeps none.

A bridge that is a later version is told apart by its greeting (section 4.4), and after the
greeting `hello` may still be refused with `protocol_version_unsupported`: both are the reason
`version` (`machineVersion`). The texts on standard error are OpenSSH's own; slices F3 and F5 check
them against the `ssh` of each system, and a text that differs there is added to the vector.

- **Only `unreachable` and `ended` are tried again by a timer**, with the client's reconnect waits
  (`reconnectDelayMs` doubling to `reconnectCeilingMs`). Every other reason waits for the person:
  the machine shows the reason and a "Try again" action, and nothing dials until they use it. So a
  machine whose services are not registered is asked to start them once, not at every wait. A press
  shows as taken for at least `copiedFeedbackMs`, since a machine that refuses ends the dial at once;
  an engine that answers is shown at once. The Mac's button says "Trying…" beside the reason. In the
  Windows and Linux window `engineConnecting` takes the place of the reason, its command and the
  button until that time has passed, and a press of `machineEngineChangedConfirm`, which accepts
  another engine, shows in the same way and for the same least time. The cases are
  `contracts/vectors/machine-try-again.json`, which both pass.
- A target that needs a password, a code or an answer about a host key is not connected in this
  version: the reason says so, and the command the person runs once in a terminal is beside it.
- The programs the client starts are ended with the route: closing a machine, or the app, ends its
  `ssh`, and the bridge ends when its standard input does.

### 4.6 Trust

SSH is the login, the host check and the encryption. The route adds no secret and no listener: the
engine still accepts on its local endpoint only connections of its own account, and the program
that connects is `soyeht connect`, run by that account. Whoever can open a shell on the account
could already speak to the endpoint (the limitation recorded in contract 08, section 2, and ADR
0165); the route makes that no wider. What it does add is on the client's side, and section 7 is
the rule for it.

## 5. The `paired` route for a computer

Built in slices F3 to F5. The engine already keeps the kind a device sends. The Rust client sends
it (`device::pair`), and its approval and list of devices say it, in the words `deviceKindPhone`,
`deviceKindTablet` and `deviceKindComputer` of `x-clientPolicy.texts`, with `pairingFullControl`
(the line of the last rule below) on the question: "Allow access for the computer ..." when the
device says a kind, "Allow ..." as before when it says none. A computer pairs through
`Set::pairing`, which sends `computer`; the credential it returns is kept with `Set::keep_paired`.
Before it sends anything it reads the engine id the link names and refuses, with `machineSameEngine`,
the local engine's and a paired machine's: the other side would otherwise keep a device this computer
cannot use. An id that only an `ssh` route claims is not refused, since pairing with a Mac reached by
`ssh` is what `machineSignedAppOnly` advises, and the paired route then wins (section 3). That first
check sees only what the client knows when the pairing starts: the local engine's id is unknown
until the local engine first connects, and the person at the other computer may take minutes. So the
engine id is checked again when the machine is kept (`Set::keep_paired`, and `Set::add` of a paired
route), and a credential refused then has its device revoked like one that could not be saved. When
the local id is still unknown at that moment, the paired route is closed once the local engine
connects (section 3) and the device stays in the other list until the machine is removed. A machine
that revoked this computer is removed before it is paired again. `Set::add` says
whether the machine was written to the file (`NotAdded::Unsaved` when it was not). No client keeps a
machine for one session only: one added by its `ssh` target that cannot be written is removed again, and
the sheet that added it says so (`machineNotSaved`). A machine a pairing made
that cannot be written is of no use and leaves a device in the other machine's list that the person
cannot see, so `keep_paired` removes it again, which revokes the device, and tells the person
(`machineNotSaved`, with `machineRemoveStillListed` when the device could not be revoked). A request
that has a kind and no comparison code shows the kind alone.

A computer pairs with a remote engine as a phone does (contract 08, section 2.2): the remote
computer opens the pairing window and shows the link, the computer takes the link as text, both show
the comparison code, and the remote computer allows it (in its signed app on a Mac; with the
person's code on Linux, ADR 0164).

- **The link is pasted.** A computer takes the link as text in its "Add machine" sheet. If the app
  also registers the link's scheme, a link that another program opens asks before it pairs, as a
  tapped link does on a phone (ADR 0129, rule 4).
- **The computer says what it is.** It sends `deviceKind` in `pair.begin` (section 6). The engine
  keeps it with the device and repeats it in the pending request, in `device.pair_requested` and in
  the device (`kind`), so that the approval and the list of devices say "computer", "phone" or
  "tablet" beside the name. Nothing is granted or refused by it.
- **One credential per saved machine.** The device key, the token and the engine's public key are
  kept under the saved machine: in the Keychain on Apple systems, and on Windows and Linux in a file
  that only the account can read (`soyeht_platform::fs`). A client may hold several; pairing with
  one more forgets none. The rule that a pairing replaces the computer a device controls (ADR 0129,
  rule 4) stays the phone app's own until the phones show several machines too (section 9).
- **A paired computer is a full remote control**, like a paired phone (contract 06). Two computers
  paired in both directions each control the other; the approval says that the device will be able
  to do everything the person can do at this computer.

**What the person sees of a paired machine:**

| State | When | Words | Tried again |
|---|---|---|---|
| connected | `welcome`, with the engine's proof | the machine and its workspaces | |
| not reachable | no answer at the address the pairing named | `machineUnreachable` | by the timer |
| no tailnet | this computer has no tailnet address | `machineNoTailnet` | when the address comes back |
| another engine answered | the proof is absent or does not verify (`not_your_mac` on a phone), or the greeting names another engine than the paired one (`engine_identity_changed`) | `machineNotPairedEngine` | by the timer: only the paired engine's own refusal of the access stops the route |
| connection limit | the paired engine knows this computer, which already holds 8 connections to it (`connection_limit_reached`) | `deviceConnectionLimit` | by the timer |
| revoked | the paired engine refuses the signed `hello` (`unauthorized`) | `machineRevoked` | no: the person pairs again |
| version | `protocol_version_unsupported` | `machineVersion` | no |

The client reports each of these as the end of the route, with the reasons of `ssh-route.json` and
these: `no_tailnet`, `not_paired_engine`, `connection_limit` and `revoked`. What ends a connection, and the reason it
gets, are the cases of `contracts/vectors/paired-route.json`; the no-tailnet case is a failed dial
to a tailnet address (`100.64.0.0/10`, `fd7a:115c:a1e0::/48`) when the way to it from this computer
starts from none (a datagram socket connected to the address says which address that is, and sends
nothing). A saved access that cannot check the engine is `revoked`: the person pairs again. An engine
that greets as another engine than the paired one (an address handed to another engine), or says
`engine_identity_changed`, is `not_paired_engine` like one whose proof fails: the timer dials again.

A pairing that is refused shows the reason the engine gave (`expired`, `consumed`, `bad_proof`,
`denied`, `revoked`, or the refusal in words of an engine that asks for the person's code).

**Removing a paired machine.** The client asks the engine to revoke its own device (`device.revoke`
with its own id, which a device may do), then deletes the credential and the saved machine. The
engine answers, and closes the device's connection after the answer. A client whose connection ended
after it wrote the request dials once more: a refusal of its `hello` as `unauthorized` is the
revocation done, and only a failure that leaves the device there (no engine to reach, or an error
answer) counts as the machine staying listed. When the machine cannot be reached, it deletes both
all the same and says that this computer stays in that machine's list of devices until it is revoked
there (`machineRemoveStillListed`).

An uninstall from the window that deletes the data asks every paired machine the same way, all at
once and under one deadline; contract 13, section 7, says what is kept of one that does not answer.

**On an engine that asks for the person's code** (Linux, ADR 0164), two rules of that decision reach
a computer, and the client says them where they bite:

- **One node, one device.** `pair.begin` is refused from a tailnet node that is already a paired
  device's. A computer is one node, so it is one device of that engine: a second Soyeht on the same
  computer (another profile, another account) cannot pair until the first is revoked.
- **A day after a revocation.** The node of a revoked device is refused for 24 hours. A computer
  that is removed from such a machine, or revoked there, cannot pair with it again that day. The
  client says so before it removes (`machineRemoveWaitsADay`) when the engine offers `pairing-code`.

A Mac engine applies neither: it records no node.

## 6. What the wire gains

All optional, all in `contracts/protocol.json`, with vectors in `contracts/vectors/messages.json`.

| Field | Type | Meaning |
|---|---|---|
| `machine` of the `welcome` | `EngineMachine`: `name`, `system` (`macos`, `linux`, `windows`; open), and optionally `architecture` and `user` | the machine the engine runs on. An engine that sends none is named by the route the client used. `name` and `user` are held to `deviceNameBytes` |
| `engine.status.keepsRunningAfterLogout` | boolean | whether the engine and what it holds go on when the last session of its account ends |
| `pair.begin.deviceKind` | text of at most 32 characters, a value of `DeviceKind` (`phone`, `tablet`, `computer`) | what kind of device asks to pair |
| `deviceKind` of a pending pairing request and of `device.pair_requested`, `kind` of a device | `DeviceKind` (open) | the kind the engine kept, repeated to the clients that approve and list devices |

The wire also gains one method, `folder.list`, and the capability that offers it, `folder-list`.

**`folder.list` lists the folders of the engine's machine**, so that a person can choose one for a new
workspace from another computer, also on a machine that has no workspace yet (`project.tree.list`
lists only inside a workspace's folder). It takes two optional texts: `path`, an absolute folder of
that machine, and `name`, one folder inside it, never a path; with neither it lists the home folder
of the account the engine runs as. The answer is the listed folder's `path`, absolute and with
links resolved, its `parent` (none at the root of a file system) and the names of its `folders`,
which count the links that lead to a folder. The names that do not start with a dot come first,
each group in the order of the names without regard to case, at most `projectTreeEntries` of them,
with `truncated` when the list is not whole. A client goes into a folder with the `path` it was
given and a `name` of the list, and up with `parent`: it joins and cuts no path of another system.
The method answers with names only and changes nothing. The local person and a paired device may
call it, and an agent's binding may not: whoever may call it may already open a terminal there.

**A folder that is not read in time says so.** The engine reads it off the Core lock, beside the
requests behind it, for at most `folderListTimeoutSec`, and then answers `folder_unanswered`. On a
Mac the first read of a protected folder (Desktop, Documents, Downloads, a removable or network
volume) waits while macOS asks on that Mac's own screen; on any system a slow disk or a share that
is gone can take as long. A client says that the folder took too long to read, and of an engine
whose `welcome` named a Mac that it may be asking for permission on its screen, and lets the person
ask again. It waits for this answer for that time and its margin before it gives the request up. A
refusal at that question answers `invalid_params`, as any folder the account may not read.

The system cannot be told to stop such a read, so it goes on after its request was answered. The
engine runs one read of a folder at a time and a small number of reads in all, and answers
`folder_unanswered` at once to a request beyond that, however many clients ask. A folder that is
slower than the time limit, not waiting on a question, therefore cannot be listed.

**At a root, the other roots.** Where a machine has more than one root (the drives of a Windows
machine, a mapped network drive among them), the answer for a root carries `roots`, every one of
them as a `path` to ask for; a client offers those that are not the folder shown. It is absent
everywhere else, and on macOS and Linux, where one root holds everything. The drives are those the
engine's own session sees.

**A network folder is written `\\server\share\...`.** `path` and `parent` never carry Windows'
extended `\\?\` or `\\?\UNC\` form, so a mapped drive that leads to a share reads as the share, and
that is what a `workspace.create` receives. A share's own root has no `parent`, so `roots` leads
back to the drives. Windows' `cmd.exe` does not start in a network folder.

**Known limit.** A network share that is no drive cannot be reached from the list: the picker has
no field to write a path in.

**A kind the engine does not know does not fail the pairing.** `pair.begin.deviceKind` is text, not
the enum: the engine keeps a value it knows and keeps no kind for any other, so a later device with
a kind an older engine has never heard of pairs and is shown by its name alone. The text has a
bound, like every text the engine reads: one over 32 characters is a malformed request and is
refused as such. The clients read the kind they are given as an open enum and show a value they do
not know as no kind.

**The names are shown, never trusted.** The engine sends `machine.name` and `machine.user` without
control characters or characters that hide text, and a client drops them again before it shows
either: a remote engine is not the client's own.

**`keepsRunningAfterLogout`, by system and by where the engine runs:**

| System | The engine runs | Answer |
|---|---|---|
| Linux | under the account's systemd user manager (its login service is a user unit) | `true` when the account lingers, `false` when it does not |
| Linux | in a login session's own scope (SSH, console) | none: what becomes of it at the logout is a setting this does not read |
| Linux without systemd | anything | none |
| macOS, Windows | anything | none in this version |

The engine finds the answer out of the Core lock (ADR 0079) and never blocks `engine.status` on it.
Before it accepts a connection it reads its machine and the first answer, so the first `welcome`
names the machine and the first `engine.status` carries the answer. It asks the user database, which
may be a directory service, once and for two seconds at most: one that does not answer costs
`machine.user` and the answer for that run, never `machine.name`. After that it reads the answer
again every minute (`soyeht_platform::session`), because an administrator can change it while the
engine runs; that read looks for one local file, and an engine with no answer to read (the last
three rows) reads nothing.
A client asks `engine.status` after each connection to a remote engine and when the person opens the
machine's details. When the answer is `false` it shows `machineLingerWarning` with a command, and a
"Check again" action that asks once more; it does not poll. The person may dismiss the warning;
the Mac keeps it dismissed for that machine until the app ends.

The command names the engine's account when the client can name it safely. The account whose
programs must keep running is the engine's, which is not the account of the person at the client,
nor the one a shell on the machine would name when an administrator runs the command. So when
`machine.user` is a user of the target grammar (section 4.2), the command is the text
`machineLingerCommandFor`, a blank, and that user. The client checks the grammar itself, on the text
it received: the person pastes the command into a shell that runs it as root, and the rule that
makes `machine.user` readable does not make it safe there. For an engine that names no user, or one
outside the grammar, the command is the fixed text `machineLingerCommand`, which names the account
of whoever runs it and so is right when the engine's account does. The `lingerCommands` cases of
`contracts/vectors/ssh-route.json` give the command for each kind of user.

## 7. What a client must not assume of a remote engine, and what a remote engine may not make it do

Built in slice F6, with a refusal in words wherever a feature cannot work.

**Not assumed:**

1. **A path is a path on the engine's machine.** A folder for a new workspace is chosen in a list the
   engine gives (`folder.list`, section 6), never in the file dialog of the client's system; a client
   that has no such list, or an engine that does not offer `folder-list`, offers nothing to choose a
   remote machine's folder with and says so (`machineFolderNotChoosable`). A list that arrives after
   another machine is in view opens nothing, and nothing is chosen. A file link opens the engine's file in an editor pane, never the
   client's file manager. A file reference in a remote pane's text is read as that machine writes
   paths, by the system its `welcome` names; while it names none, or one the client does not know,
   the client marks no file reference there.
2. **A file of the client reaches the engine as bytes.** A dropped or pasted file is sent as an
   attachment (contract 08, section 8), as a phone sends it; its path on the client is never sent.
   A text field of the Mac takes a dropped or pasted path back out on a remote machine's window
   (`check_mac_path_fields.py` holds every field to it).
3. **A web pane is drawn by the app on the engine's machine** (contract 11). A client declares the
   `web_host` capability in `hello` on the `local` route only. On the `ssh` route the engine would
   accept it, because the connection is a local human's, so the rule is the client's: it never
   sends it there. A client asks a remote engine for no web pane in this version and says why
   (`machineNoWebPane`).
4. **The sign-in of a harness happens on the engine's machine.** A remote server may have no browser;
   the client shows the address or the code the harness gives, and does not open the client's browser
   as if it were the server's.
5. **An address of the machine's own is not the client's.** A link to `localhost` or a loopback
   address in a remote terminal or a remote agent's reply points at that machine. The client does
   not open it on its own computer; it says where the address is (`machineLocalAddress`).
   The rule is `machines::remote_own_address` (`MachineAddress` in the Swift client), and its cases are `contracts/vectors/own-address.json`,
   which every client passes. The address is read the way a browser reads it (the WHATWG rules: short,
   decimal, hexadecimal and octal IPv4, percent-encoding, IDNA, `\` as `/`, the host after the last
   `@`), and these hosts are the machine's own: `localhost` and `*.localhost`, `127.0.0.0/8`,
   `0.0.0.0/8`, `169.254.0.0/16`, `::`, `::1`, `fe80::/10` and an IPv4 address of those carried in
   IPv6. A tailnet address and any other address are another machine's. A link opens only when it is
   known to lead somewhere else: a web address (`http`, `https`, `ws`, `wss`) whose host is not one of
   those, or a `mailto:` address. Anything else is not opened, and the client says so
   (`machineLinkNotOpened`): text the URL rules reject, `file:` in every form, and every other scheme.
   So a link with a scheme of an application or a protocol (`vscode://`, `obsidian://`,
   `ssh://host/`) is refused today, wherever it leads; the Windows and Linux window keeps that
   unless this rule names the scheme. What a pane of the client's own engine shows is not held to
   this rule.
6. **Voice, the avatar's drawing and dictation run in the client** (contract 20). Only text crosses.
7. **Usage, readiness, settings and skills are per engine.** A client shows them for the machine in
   view and does not add them across machines. A place of panes with none to draw speaks of the
   computer in view and no other. This computer, when its engine does not answer, shows its checklist
   (contract 12), with the way to start that engine and to copy this computer's diagnostics. A saved
   machine that is not connected, for whatever reason, shows its name, `machineAway` and the way back
   to this computer, under the strip that holds its state, `Try again` and `Remove`; it never shows
   this computer's checklist, service or diagnostics. An engine that answers, here or on a machine,
   offers to open a pane and shows its own checklist while something is missing there; only then does
   the editors' place show its "Open a file" surface, and the web place its list of local servers.
   The setup part of Preferences follows the same rule, and shows the name and the state of a machine
   that is not connected. The Diagnostics and Updates parts of Preferences are this computer's,
   whichever machine is in view. The Windows and Linux window starts its own engine (ADR 0102), so
   for this computer it says how that stands instead of the checklist, with the diagnostics; and it
   has no strip, so the state of a machine, its command and `Try again` stand in the same place, and
   `Remove` is in its list of machines. The rule is `EngineInView` in the Swift client and in
   `soyeht_client::machines`, and its cases are `contracts/vectors/engine-in-view.json`, which both
   pass.
8. **Two engines may differ in version.** A client reads each engine's `welcome` and offers on each
   machine what that engine offers (`capabilities`).
9. **A question names its machine.** The trust prompt of a folder (contract 18), a permission
   request and a notification of a remote engine say which machine they are about.

**Not obeyed.** A remote engine may be another person's, or a machine that was taken over. On its
word alone the client does none of these:

1. **Draw or drive a web view.** `web.command` is answered only on the connection of the local
   engine; from any other it is refused with an error and nothing is drawn.
2. **Open an address, a file or a program** of the client's computer. A link from a remote machine
   opens only when the person chooses it, by the rules above.
3. **Read or write a file of the client's computer.** What goes to the engine is what the person
   attached, and what comes from it is saved only where the person says.
4. **Run the client's own command line.** What the app does through its bundled `soyeht` (the login
   service, the diagnostics report, crash reports, the uninstall) is about the client's computer and
   is offered for the local engine only.
5. **Start, change or update the client.** The update of the app is the app's own (contract 15).
6. **Choose a credential.** Which token or key the client presents is decided by the saved machine
   (section 3), never by an id or a name the other side sends.

Where each is proved in the Rust client (`apps/desktop/crates/soyeht-client/tests/`): 1 by
`ssh_route.rs` (and the paired route's own hello carries no `web_host`); a web pane command that the
person gives a remote machine is refused with `machineNoWebPane` before it is sent, and a refusal for
the role (`forbidden_role`) of a decision that is the signed app's (trusting a folder, pairing or
revoking a device) is shown as `machineSignedAppOnly` only when the engine is a Mac reached by `ssh`
(its welcome names `macos`); a paired machine, a Linux or Windows machine and an engine that names
no machine keep the engine's words, and so does any other role refusal, all in `remote_refusals.rs`; the
avatar packages have one folder, so when a client holds a set of engines only the local one keeps them,
and a client with one engine (the phone) keeps that engine's (`remote_refusals.rs`: an engine that
does not keep the folder has its fetch answered as failed and its prune and removal answered as not
carried out, with nothing sent to the engine, and a client with one paired engine does prune). 2 for an address of the machine's own by
the classifier (`machines::remote_own_address`, which passes `own-address.json`) and, in the Windows and Linux
window, by `machines::address_refusal`, which every click on what a pane shows goes through: its cases for this
computer, an `ssh` machine and a paired one are in `soyeht-client/src/machines/pane_links.rs`; a click on a
terminal link and on "Open Link" of its menu in `soyeht-desktop/src/terminal_input.rs`, and on a link of an
agent's reply in `soyeht-desktop/src/views/markdown.rs`; a test in `soyeht-desktop/src/file_open.rs` counts, in the window's three
crates, every call that opens or starts something on this computer, so that a new one (an `open_url` that is not
the client's own address) fails it. A file
reference in a remote pane follows the first rule of "Not assumed": the window does not look its path up on the
client's disk and sends it to the engine as written (`machines::file_opening`, in the same tests); how its text is
read is `machines::paths_dialect`, and an answer about a file that comes after another machine is in view opens
nothing (`soyeht-desktop/src/file_open.rs`). The folder dialog, the bytes of an attached file and the words of a
remote web pane are `soyeht-client/src/machines/host_files.rs`, with the places a person reaches them in
`soyeht-desktop/src/folder.rs`, `attach.rs` and `views/web.rs`. The picker that lists a remote machine's
folders is `soyeht-client/src/folder_picker.rs`, `soyeht-desktop/src/folder_flow.rs` and
`views/folder_picker.rs`, and `folder.list` itself is `soyeht-engine/src/folder_list.rs`. 6 by `paired_machines.rs` (an engine that greets as another saved machine gets no
`hello` and no credential). 3, 4 and 5 hold because no message of an engine reaches those calls.

**A known limit.** A client on the `ssh` route is the local human of that account, so the engine
keeps what it keeps per local client (the focused workspace and pane) in the scope it gives every
local client of that account and `client` name. A window open on the machine itself and a client
of the same kind that reached it by `ssh` therefore share focus: one moving it moves the other's.

## 8. Latency and reconnection

The route adds the round trip of the network to every key. There is no local echo in this version.
A key gets two small frames back, its answer and its echo. On the `paired` route the engine must send
each at once: a connection it accepts from the network is set to no-delay, as the local loopback
endpoint already is. It was not when this contract was written (the measurements of ADR 0179); the
change that sets it is the engine's own, apart from these slices. A client subscribes only to the
streams of the panes it shows (ADR 0172), so the traffic follows the window and not the number of
panes on the machine.

**Reconnection.** A route that ends is dialled again after the client's waits (`reconnectDelayMs`
doubling to `reconnectCeilingMs`). A network that goes away without a word is noticed by `ssh` after
`sshAliveSeconds` times `sshAliveMisses`, a minute, and a wait may be half a minute long, so the
waits alone do not bring a machine back quickly. The rule that does (`wake` in
`contracts/vectors/reconnect.json`) applies **when the client's system wakes, or says that its
network path changed**:

- **a route that is waiting** to be dialled is dialled at once, and its waits start over;
- **a route that is live** is asked one cheap request (`engine.status`) and given `machineProbeMs`
  to answer. An answer leaves it alone: a path change that did not break the route costs it
  nothing, and a pane keeps its stream. No answer ends the route and dials it at once.

A network that keeps changing wakes again and again, so one probe is in flight at a time, and two
dials that wakes force are at least `wakeDialFloorMs` apart: a wake that comes sooner dials when the
floor is over, unless the waits have dialled by then.

The targets, measured by slice F7 on a wired network, the tailnet with a direct path and the tailnet
through a relay:

- the 95th percentile from a key to its echo is at most the same percentile on the machine itself,
  plus one round trip, plus 5 ms;
- after a wake or a path change a waiting route starts to dial within 1 s, unless a wake forced a
  dial less than `wakeDialFloorMs` before, and a dead one within `machineProbeMs` plus 1 s, and
  the machine is back in the time its route takes to open (the greeting, or the WebSocket's
  handshake);
- a network that fails with no event is noticed within `sshAliveSeconds` times `sshAliveMisses` on
  the `ssh` route.

## 9. Slices

| # | Slice | Proves |
|---|---|---|
| F1 | this contract, the three decisions, the wire fields of section 6, the policy of the route and their vectors | an older client and a newer engine, and the reverse, still agree |
| F2 | `soyeht connect`, a package of the engine programs for a server without a screen, the engine's `machine`, the logout answer and the kind of a device; `SECURITY.md` says what the `ssh` route gives | a clean Linux server goes from nothing to an engine that survives the logout, with no screen; the bridge passes the statuses and the greeting of `ssh-route.json` |
| F3 | the Rust client: routes, saved machines and one engine handle per machine | two engines in one session, with separate reconnects and no id of one sent to the other; `ssh-route.json` and `wake`; `web_host` is sent on the local route only and `web.command` from another engine is refused; a changed engine id reuses nothing; a second route to one engine is refused |
| F4 | the Windows and Linux window: adding a machine, machines in the workspace list, the remote folder tree | one window with local and remote workspaces |
| F5 | the shared Swift client and the Mac app: the same, and the Mac as a paired device | the Mac shows a Linux server and another Mac beside its own workspaces; the same tests as F3; the iPhone and iPad build holds no code that starts a program |
| F6 | section 7, feature by feature | an acceptance list run from a Mac to Linux and from Linux to a Mac |
| F7 | the measurements of section 8, sleep and wake, a lost network, an engine restart, two versions | the numbers, in a dated report |

Also for F7 to measure and report: how long a bridge whose client vanished without closing stays on
the machine (it ends when the SSH server notices, which is that server's setting); and whether the
class of service `ssh` gives a session without a terminal (`IPQoS`) costs latency on a wireless
network.

After these: approving a pairing on a Linux server without a screen, at the terminal or through a
client on the `ssh` route (a decision under ADR 0164); copying the server package from the client;
the phones and tablets with several machines; `agent.message` and helper agents across engines; an
id of the installation, apart from the engine's, if a machine must be known across a reset of its
data.

## 10. Outside this version

A relay for machines that share no network with the client; a password or a code typed into the app
for SSH; local echo; a Windows computer as the remote machine; the `ssh://` form of a target.

Moving a running agent pane from one machine to another is not part of this contract's slices. It
is contract 26 (decision: ADR 0187), which builds on the rules above: the engines still do not know
each other, and the client that holds both connections carries the move.
