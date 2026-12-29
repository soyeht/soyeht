# Soyeht on a server

A machine with no screen (a Linux server with the GPUs, a headless computer in a rack) can run the
terminals and agents of a Soyeht workspace while the window stays on your laptop. This page installs
the engine on that machine and checks the way a client reaches it. The design is contract 22
([remote machines](contracts/22-remote-machines.md)); the install is the server archive of ADR 0121.

The archive holds the command line (`soyeht`), the engine, the terminal supervisor and the MCP server
the engine gives its agents. It holds no window, no graphics library and no voice model. Installing
it needs no root and no desktop session.

## What the machine needs

- Linux on x86_64 or aarch64 with systemd (the login services are a systemd user unit, ADR 0114) and
  glibc 2.35 or newer: Ubuntu 22.04 or later, Debian 12 or later, Fedora 36 or later.
- An account of yours, reachable over SSH with a key. The engine, its terminals and your agents all
  run as that account.
- `git` and Node.js, if you will run agents there: the harnesses and their sign-ins (Claude Code,
  Codex, Cursor, OpenCode, Antigravity) belong to the machine they run on, so sign in to each on the server.

## Install

Download the archive for the server's architecture from the
[releases page](https://github.com/soyeht/soyeht/releases) (on the server, or on your laptop and
copy it with `scp`), check it against the release's `SHA256SUMS`, unpack it and run the installer:

```sh
sha256sum -c --ignore-missing SHA256SUMS
tar -xJf soyeht-<version>-linux-<arch>.server.tar.xz
cd soyeht-server-<version>-linux-<arch>
./install.sh
```

`install.sh` does four things, all inside your home folder:

1. copies the programs to `~/.local/lib/soyeht-next` and links `soyeht` in `~/.local/bin`, where a
   client looks for it when your login shell has not put that folder on the `PATH` (`--prefix DIR`
   puts them in `DIR/lib/soyeht-next` and links `soyeht` in `DIR/bin`, so link it into
   `~/.local/bin` or add `DIR/bin` to your login `PATH`);
2. runs the programs once, so a build that cannot start on this machine is reported now;
3. registers the engine and the supervisor to start at login and starts them
   (`soyeht service install`; `--no-service` skips this and leaves the registration to you);
4. when it registered them, asks for the account to linger, so they keep running after the last
   logout (next section).

Run it again from a newer archive to upgrade; a build that does not start on this machine is refused
before anything installed is touched. A running engine keeps the file it started from; restart
the services to use the new programs: `soyeht service stop`, then `soyeht service start`.

### Keep it running after you log out

A systemd user manager stops with the account's last session unless the account lingers, and a
server you log out of is exactly that. The installer tries `loginctl enable-linger` for you. On most
systems an administrator has to allow it, and then the installer prints the one command to run once,
as an administrator:

```sh
sudo loginctl enable-linger "$USER"
```

The engine knows whether the account lingers and says so to a client, which shows the same command.
The terminals and agents you start on the server are held by the supervisor and survive the window,
your laptop sleeping and the SSH connection ending; with lingering they survive a logout too.

The login units carry the same names whichever package registered them (`soyeht-next-*.service`). If
the window's `.deb` is also installed on this machine and its `soyeht service install` is run, the
units are re-pointed at `/usr/lib/soyeht`, and the installer here points them back at
`~/.local/lib/soyeht-next`; keep one of the two.

## Check that a client can reach it

A client reaches the engine with your own `ssh`, which runs `soyeht connect --start` on the server
and carries the engine's bytes over the connection (contract 22, section 4). From your laptop, run
what the client runs, with your own target:

```sh
ssh -T <target> 'exec sh -c '\''PATH="$PATH:$HOME/.local/bin" exec soyeht connect --start'\'''
```

It must print `soyeht-connect 1` on a line of its own and then the engine's first frame (a few
bytes of length and a JSON text that names `auth.challenge`), and wait. End it with Ctrl-C. When it does not, the exit status says why before any
greeting:

| `ssh` ended with | Meaning | What to do |
| --- | --- | --- |
| 127 or 126 | `soyeht` is not installed for this account, or not on a path a login finds | run `install.sh` as this account; its link in `~/.local/bin` is where the client looks |
| 5 | the engine and the supervisor are not registered at login | `soyeht service install` on the server, or run `install.sh` without `--no-service` |
| 6 | the service manager refused, or the engine did not answer in time | `soyeht service status` on the server, and its log under the data directory |
| 4 | the engine's socket was bound by another account | use the account that installed it |
| 255 | `ssh` itself failed: the host, the key, or the host key | the message `ssh` printed; accept the host key once by hand |

To add the server, open the list of machines at the top of the window on the Mac and choose
"Add machine…", or choose "Add a machine…" in the "+" menu on Windows and Linux, then enter that
same `ssh` target (`user@host`, with `:port` when the port is not 22).

## Remove it

```sh
~/.local/lib/soyeht-next/uninstall.sh                  # keeps your data
~/.local/lib/soyeht-next/uninstall.sh --delete-data    # deletes your data too (keeping project folders unless you also pass --delete-projects), after you type "prod"
```

The script stops and unregisters the engine and the supervisor (`soyeht uninstall`, which ends the
terminals they hold), removes the programs, the `soyeht` link and the folders the installer made for
them (once empty), and turns lingering off again if the installer of this folder turned it on
(`--keep-linger` leaves it). With another `--prefix` at install time, run the script under that
prefix.

Two things belong to the account, not to this folder:

- **Lingering.** The script goes by what this install did. If something else has come to rely on
  lingering since (another install, or an administrator who turned it on again), turn it on again
  with `loginctl enable-linger`.
- **The login services.** There is one set per profile. If a `.deb` or an AppImage on the same
  account registered them last, `soyeht uninstall` removes them all the same; register them again
  from that install with its `soyeht service install --programs <its program folder>`.

## What this gives whoever has your SSH access

Anyone who can sign in to the account over SSH is you to the engine there: the route adds no listener
and no secret of its own, and `soyeht connect` reaches the same local socket your own shell could.
Protect the account the way you protect the server's login. [SECURITY.md](../SECURITY.md) says the
rest.

## Other systems

The server archive is Linux only for now. A Mac with no one at it runs the Mac app, which registers
the same login services; the desktop packages of [docs/platforms.md](platforms.md) cover Windows.
