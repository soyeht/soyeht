# ADR 0210: A terminal has the variables of the person's login session

- Status: accepted
- Date: 2026-12-22

## Context

The supervisor clears the environment of every process it starts and gives it a fixed list of
names (`HOME`, `PATH`, `LANG` and a few more), because its own environment holds things that are
not a pane's: the choice of profile, whatever the engine or a service manager put there. The engine
can add a handful of names, each checked (ADR 0137, ADR 0165). That stays.

The list left out the login session. On Ubuntu 26.04 a terminal pane had no `XDG_RUNTIME_DIR`, so
`systemctl --user` could not reach the user manager, and `soyeht service status` typed there read
the failure as "not registered, not running" while both units ran. Every program that needs the
session's bus, screen or key agent had the same problem: `notify-send`, `xdg-open`, a window
started from the terminal, `ssh` with a key that sits in the agent. In any other terminal they work.

Passing the supervisor's own values is not enough on Linux. The unit is started with the user
manager, before a desktop exists, so it has `XDG_RUNTIME_DIR` and no screen. The desktop tells the
manager its variables later (`systemctl --user import-environment`), and the manager gives them to
what it starts from then on. That is where a terminal application started by the manager has them from.

## Decision

**A terminal is given the listed variables of the login session, beside the inherited ones.** The
list is per system and in one file, `engine/soyeht-ptyd/src/session.rs`.

**A terminal an agent asks for is a terminal.** The one a harness opens for a command, a delegated
or background agent's included, and the one that signs a harness in are given the whole list, the
key agent too, on Linux and on macOS, and workspace trust does not decide it: a harness in a pane
reaches what the same program reaches in the person's own terminal. The adapter process that
drives an agent and a language server, which are started on pipes, are given none of the list.

| System | Names | Value from |
| --- | --- | --- |
| Linux, session | `XDG_RUNTIME_DIR`, `DBUS_SESSION_BUS_ADDRESS`, `SSH_AUTH_SOCK`, `XDG_DATA_DIRS`, `XDG_CONFIG_DIRS`, `XDG_CURRENT_DESKTOP`, `XDG_SESSION_DESKTOP`, `DESKTOP_SESSION`, `XDG_MENU_PREFIX`, `KDE_FULL_SESSION`, `KDE_SESSION_VERSION`, `GTK_IM_MODULE`, `QT_IM_MODULE`, `XMODIFIERS` | the user manager, else the supervisor's own |
| Linux, screen | `WAYLAND_DISPLAY`, `DISPLAY`, `XAUTHORITY`, `XDG_SESSION_TYPE` | the user manager alone once it names a screen (`WAYLAND_DISPLAY` or `DISPLAY`), else as above |
| macOS | `SSH_AUTH_SOCK` | the supervisor's own, which launchd set |
| Windows | every variable of the account, `SOYEHT_` ones left out | the registry, read when the terminal starts |

**On Windows a terminal starts from the variables of the person's account**, the system's and
theirs, as Windows builds them anew (`CreateEnvironmentBlock`), and the inherited names go on top.
No shell of Windows reads them, as a login shell of the other systems reads its profile: they
come from the program that starts it. A list would leave out what the person set themselves
(`HTTP_PROXY`, `JAVA_HOME`). `PATH` is the account's too, in a terminal and where the engine looks
for a harness, so a program installed while Soyeht runs is found. When Windows does not answer, a
terminal has the inherited names alone, and the failure is logged by its kind.

**On Linux every process also inherits `XDG_CONFIG_HOME`, `XDG_DATA_HOME`, `XDG_STATE_HOME` and
`XDG_CACHE_HOME`.** They are not of the session: they say where the person's files are, as `HOME`
does, and an adapter that is not told reads an empty folder.

**The user manager is asked when a terminal starts** (`systemctl --user show-environment`), with
a deadline of one second, before the supervisor takes its state, and the answer stands for ten
seconds, so a workspace that opens many terminals asks once. A manager that does not answer, or a
system without systemd, leaves the supervisor's own values, which are the session's when the
window started it (ADR 0102). The failure is logged once, by its kind. A manager that hangs stalls
the start by up to about two seconds (the 1 s deadline plus the pipe grace after the kill), at most
once per 10 s per engine connection, and input to other terminals waits meanwhile. `systemctl` is
resolved from the supervisor's own `PATH`. What it prints is read as systemctl(1) documents it: the
plain value, or `$'...'` with C escapes when a shell would read something in it.

**A program that reads a pane's conversation from its harness's server is given what a terminal is
given.** The engine runs it (contract 28), and it starts the person's background service when that
is not running, so a service it starts must not lack the session the pane has. The engine takes both
lists from one function (`soyeht_ptyd::terminal_environment`) and asks the user manager itself,
with the same deadline and the `systemctl` of its own `PATH`; where the table says the supervisor's
own values, these are the engine's own. It asks when a pane's conversation is first listed, off the
Core lock. The answer is one for the whole engine process, not one per connection, and stands for
ten seconds; so does the lack of one, which is not asked for again at once. A manager that hangs
delays that first listing by up to about two seconds, and the first listings of other panes wait
behind it. The failure is in the engine's log under the name the supervisor's has,
`ptyd.session_environment_unknown`.

**The screen comes from one place.** A supervisor can outlive a session. Once the manager names a
screen, none of the four screen variables of the supervisor's own is used: an old
`WAYLAND_DISPLAY` beside a new `DISPLAY` would send a program to a screen that is gone. The desktop's
name and the input method are not of the screen: a session that tells the manager only its
`WAYLAND_DISPLAY` keeps the ones the supervisor has.

**The window does not send its environment.** It would be a way for any client, one on another
computer included, to set a pane's environment, and the manager already has the values.

**`soyeht service` does not read silence as a no.** `systemctl is-enabled` and `is-active` print
the state of a unit that is off; when they fail and print none, the manager was not reached, and
the command fails with a sentence. The Task Scheduler question has the same rule in `status`. A
command that changed something and worked does not fail because the report after it could not be
made: it says so in the report (contract 13, section 3).

## Why each name is safe to pass

They are addresses, paths and names of a desktop, none is a secret: what they lead to (the bus, the
agent, the X authority file) is open to every program of the same account by the owner of the
socket or the file. Names a manager's environment can also hold stay out, because the list is of
names and not of patterns: tokens put in `environment.d`, `LD_PRELOAD`, `NOTIFY_SOCKET`,
`CREDENTIALS_DIRECTORY`, and everything of Soyeht's own. The values are not written to the
supervisor's registry.

Left out on purpose: `GPG_AGENT_INFO` (unused since GnuPG 2.1, which finds its socket under
`XDG_RUNTIME_DIR`), `GNOME_KEYRING_CONTROL` (the keyring is reached over the bus), `XDG_SESSION_ID`,
`XDG_SEAT` and `XDG_VTNR` (they name a login the terminal is not in).

## Consequences

- The session's variables are read when a terminal starts. One that was open before the person
  logged in to a desktop keeps what it had, like a terminal multiplexer's.
- A program in a terminal pane can use the person's key agent, as in any terminal. That includes a
  harness the person starts there and the commands an agent runs in a terminal of its own.
- A window manager that never tells the user manager its screen, with a supervisor started at
  login, still has no screen in a pane; its configuration needs the usual `import-environment`.
- The Linux supervisor now runs a command of its own, so it keeps the one small shell with which
  `soyeht-process` ends the commands of a program that died.
- `soyeht service status` and `soyeht connect --start` now fail where they said "not registered"
  when the unit files are there and the user manager cannot be reached.

## Checked on the other systems

- **macOS.** The launchd agent of the supervisor has `SSH_AUTH_SOCK` and `TMPDIR`. `TMPDIR` was
  already passed; `SSH_AUTH_SOCK` was not, so `ssh-add -l` in a pane found no agent: the same hole,
  closed here. launchd gives no `LANG`, which terminal applications set from the account's region;
  a pane has none. That is not a session variable and is not changed here.
- **Windows.** The list had the system and the account folders. It lacked `COMPUTERNAME`,
  `USERDOMAIN`, `CommonProgramFiles` and, more important, the variables the person set for the
  account (`JAVA_HOME`, `GOPATH`), which no shell start-up file brings back. The right source is
  the account's own environment block, not a longer list. Changed since: a terminal starts from
  that block (see the decision).
