# ADR 0179: A Linux server is reached through the person's SSH

- Status: proposed, and being built by slices (contract 22, section 9). Slice F1 (this change) is the
  contract; the command and the clients' route are slices F2, F3 and F5.
- Date: 2026-12-09
- Builds on contract 08, section 2 (the local endpoint is the account's), ADR 0086 (the system seams),
  ADR 0114 (the service seam), ADR 0164 (pairing on Linux needs the person's code), ADR 0165 (a program
  of the same account is the person), ADR 0178 (a window shows several engines). With ADR 0180, which
  gives the other route.

## Context

The machine a person most wants beside their laptop is a Linux server: more cores, the GPUs, always
on. To be a remote engine of ADR 0178 it has to be reached, and the engine has one way in from
another computer today: a paired device, over the tailnet (contract 06). For a server that way is
closed twice.

- **Nobody can approve the pairing.** On Linux a pairing is approved by typing, in the Soyeht window of
  that computer, the code the new device shows (ADR 0164). A server has no window.
- **The server is often not on the tailnet as the engine needs it.** The engine listens only on a
  Tailscale tunnel interface and asks the local daemon who connects; a server with no Tailscale, or
  with Tailscale in userspace mode, has no listener and pairs nothing (ADR 0164). Installing a
  network on a server is an administrator's act, and the person is often not the administrator.

What every such server does have is an SSH server and the person's key. SSH is how the person already
logs in to it, with a host key they have accepted, and a shell there can already speak to the engine:
the local endpoint accepts every program of its account (contract 08, section 2).

## Options

1. **Pair the server over the tailnet.** One route for every machine. It needs a way to approve a
   pairing with no screen, a tunnel interface on the server, and it leaves out every server whose
   owner will not install a network.
2. **Start the system's `ssh` and run a bridge on the server.** The client arrives as the account,
   through the door the account already has.
3. **An SSH library inside the clients.** No dependency on a program of the system, but a second
   reading of the person's configuration, keys, agent, certificates, security keys and jump hosts,
   in two languages, each of which would be wrong in its own way.
4. **Forward the engine's Unix socket** (`ssh -L local.sock:remote.sock`). No command on the server.
   The client must know the socket's path on the server, the SSH server must allow that forwarding,
   and it does not exist for the endpoint of a Windows machine.
5. **Let the engine listen on the local network.** Contract 06, rule 1, forbids it, and it would put
   the engine's own login in place of SSH's.

## Decision

**Option 2**, as contract 22, section 4, writes it.

- **`soyeht connect`** is a command of the command line (`soyeht-cli`, which does not depend on the
  engine crate and gains no dependency for this). It connects to the local
  endpoint through `soyeht_platform::local`, as every local client does, writes the greeting line, and
  copies bytes both ways. It parses no frame. With `--start` it starts the supervisor and the engine
  through the service seam when none answers.
- **The client starts `ssh`**, with options that ask nothing of the person (`BatchMode=yes`) and keep
  the line alive, and reads frames from its standard output after the greeting. The Windows and Linux
  app starts it through `soyeht_platform::process`; the Mac app starts it from the shared Swift client.
  The iPhone and iPad app starts no program and does not take this route: its build holds none of
  this code.
- **The invocation is exact, and it is data.** The person's configuration decides how the machine is
  reached and trusted, and nothing else: the client fixes the options that would let a configuration
  run another command, ride a shared connection, open forwardings or change the bytes, puts `--`
  before a target that it has checked against a grammar, and sends one remote command, the same
  text for every machine. The target, the arguments, the greeting and the reason of every end are
  cases of `contracts/vectors/ssh-route.json`, which both clients pass (contract 22, section 4).
- **`--start` starts the login services and nothing else**, once, under the lock a window takes to
  start them (ADR 0102). A machine where they are not registered says so with a status of its own,
  and the client asks the person to register them instead of asking again at every wait.
- **Only a lost line is retried.** A route that could not be reached, or that ended, is dialled
  again by the client's waits, and at once when the client's system wakes or its network changes.
  A route that needs the person (a sign-in, a host key, an install, another version) waits for them.
- **The role is the account's.** The engine sees a local connection of its own user and gives it
  `human_local`. Nothing in the engine knows the connection came from far away, and nothing needs to.
- **A server needs the engine programs and nothing else.** A package of `soyeht-engine`,
  `soyeht-ptyd`, `soyeht-mcp` and `soyeht`, with no window, is installed in the person's own folder
  with no administrator rights, and `soyeht service install` registers the login units (ADR 0114).
- **The engine says whether it survives the logout.** A systemd user unit stops when the last session
  of the account ends unless the account lingers, and the person's last session is the SSH one. The
  engine reports it (`engine.status.keepsRunningAfterLogout`), and the client shows the command that
  an administrator runs once on the server. The seam does not run it: it needs rights the person may
  not have.

## Measured

A spike on 2026-12-09, with no product code: an engine of this repository on a Linux server (x86-64,
a release build) and a script that types 300 to 400 keys into a terminal pane running `cat`, timing
each from the send of `pane.input` to the first output frame.

| Where the script ran | Key to echo, median | 95th percentile |
|---|---|---|
| on the server, on the local socket | 2.4 to 2.6 ms | 2.8 to 2.9 ms |
| on the server, through a byte bridge on standard input and output | 2.7 ms | 2.9 ms |
| on a Mac, through `ssh` and a byte bridge on the server | 6.8 to 8.8 ms | 15 to 96 ms |
| on a Mac, through `ssh` and a forwarded Unix socket | 8.1 to 9.1 ms | 96 ms |

The Mac reached the server over Wi-Fi, on a network whose own round trip (ping) had a median of 4.7
to 5.0 ms and a 95th percentile of 72 to 77 ms in the same minutes. The bridge costs about 0.1 ms.
The median over SSH is the server's own time plus the network's round trip plus at most 1.5 ms, inside
the target of contract 22, section 8. The 95th percentile followed the network's and cannot be judged
on that link; slice F7 measures it on a wired one. Opening the route took 200 to 290 ms through
`ssh`, once per connection.

The same spike found the bridge and the forwarded socket equal, so option 4 buys nothing.

It also timed the other route, a paired device on the engine's WebSocket, on the server's loopback
(the test engine, with the approval of ADR 0164 by the person's code). The answer to a key came in
2.5 ms and its echo in 42.8 ms, every time: the engine does not set no-delay on the connections it
accepts from the network, so the echo, the second small frame, waits for the peer to acknowledge the
first, which a Linux peer does after 40 ms. With the accepted connection set to no-delay (tried in the
spike's copy of the engine only) the echo came in 2.6 to 2.8 ms, as on the local socket. That change
is the engine's own, made apart from these slices (contract 22, section 8), and it serves the phones
as well.

## Consequences

- The Mac app and the Windows and Linux app start a program of the system. The route does not exist
  where there is no `ssh` program; the client says so.
- No password and no code is typed into the app in this version: the route asks nothing, and a target
  that needs an answer is reported with the command the person runs once in a terminal.
- A login that prints text before a command is tolerated up to `bridgePreambleBytes`; one that prints
  on every command after the greeting breaks the frames, and the connection ends as any broken one.
- On a Mac the route gives an unsigned local client, which the engine refuses the signed app's
  decisions. A remote Mac takes the route of ADR 0180.
- The security of the route is SSH's. A person who gives a key to a server gives its holder the
  account, and with this route the engine of that account; it was already so for any program run
  there (ADR 0165).
- `docs/app-store.md` says the iPhone and iPad app does not use SSH. It stays true: this route is the
  computers'.
