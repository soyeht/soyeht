# ADR 0135: The login unit leaves the PATH to the engine

- Status: accepted
- Date: 2026-11-03

## Context

A clean `.deb` install on Ubuntu 26.04 arm64 showed that the engine a systemd user unit starts at
login can see different tools than the engine the window starts. The unit written by `soyeht
service install` fixed `PATH` to `/usr/local/bin:/usr/bin:/bin:~/.local/bin:~/.cargo/bin` (contract 13
section 2, written by the renderer of ADR 0114), a stand-in for the login shell that systemd does not run.

The engine does not need a stand-in. It asks the person's interactive login shell for the `PATH`
its agents get (`agents::environment`: `bash -l -i -c 'printf "$PATH"'`, remembered in the data
directory and asked again in the background), and falls back to its own `PATH` only when that shell
cannot be asked. The window-started engine and the login-started one run the same probe. What
differs is the `PATH` the shell starts from, because a login shell adds to the one it inherits:

- the window's engine inherits the window's, which the person's session built;
- the unit's engine inherited the fixed list, which holds nothing the session added outside the
  shell's startup files (an `environment.d` entry, a desktop's own folders), and is the whole
  answer when the probe fails (a slow `nvm`, a shell the probe cannot ask).

## Decision

**A systemd user unit names no `PATH`.** The engine and the supervisor start with the environment
of the user's manager, which a desktop session fills from the login environment, so the base the
probe starts from is the one the window has. The shell adds what the person's startup files add,
as it does for the window. Nothing in the unit has to know where `nvm`, `~/.npm-global`, `volta`
or `mise` put a program.

**The engine's own lookups use the launch `PATH` too.** The agents already got it, but four callers
looked at the engine's own process `PATH`: `wt` for task worktrees (`tasks/worktree.rs`), the
availability of `git` (`readiness.rs`, and the `git` that `wt` starts), the readiness rows for `git`
and `wt`, and `lsof` (`web/system.rs`). With the fixed list gone, an engine started at login would
have lost `wt` in `~/.local/bin` or `~/.cargo/bin`, which the manager's `PATH` does not name. They
now search `agents::environment::launch_search_path()`, the same answer, and `wt` is started with
it as its `PATH`.

**The same for every git the engine runs.** The editor, the task review and a session move first
stayed on the process `PATH`, because `git` itself sits in a system folder. The programs git starts
need not: a filter driver such as Git LFS, or a credential helper, is wherever the person installed
it, and a move failed for want of one. So every git of the engine takes one probe,
`agents::environment::git_probe()`, whose search path is the launch `PATH`. `soyeht-vcs` stays
below the engine (ADR 0079): it is handed that function (`GitEnvironment`) and asks it off the
Core lock, once for each inspection of the editor, so its commands see one answer when a rescan
lands between them. `tests/blocking_io_rule.rs` keeps `Probe::system` out of every other shipped
source of the engine.

What follows from it:

- The git that runs is the first on the login `PATH`: it can be a package manager's, or a
  version manager's shim, with its own system configuration and its own version.
- The editor runs it several times for one `file.diff`, so a slow shim is paid at each file it
  opens.
- Only `carry` (the parts of a move that write) and `wt` ask for git 2.31 or newer, the first that
  reads settings from the environment. The editor and the task review do not ask: they pass their
  settings as arguments.

**Only absolute entries, for what the engine starts by itself.** A shell's startup files can leave
an empty entry in `PATH` (`"$UNSET:$PATH"`, a trailing `:`) or a `.`, and both name the folder a
program runs in. For the engine's git that is a repository someone else may have written: with the
person's own `filter.lfs.*`, a `git-lfs` at its root would run when a task review or a move reads a
changed file (the editor's reads start no filter), and an `ssh` there when a move pushes. So `launch_search_path()` drops
every empty and relative entry, on every system, and when none is left takes the system's program
folder, because an empty `PATH` is again the current folder. What the person starts, a harness or
a terminal (`launch_environment()`), keeps their `PATH` as it is, as their own terminal does: it
is theirs, and the engine does not change what a command typed there finds.

**The Mac keeps its list.** launchd starts a program with almost no environment and no session to
import one from, so the agent still names the system and user tool folders under the shell's
answer (ADR 0120). Only the Linux `LINUX_SYSTEM_PATH` is gone.

**A Windows task already names none.** The task starts with the account's own environment, and the
engine there has no login shell to ask: its launch `PATH` is its own process `PATH` (the machine
and user `PATH` of the registry as they were at logon). A window opened later inherits the
Explorer's, which is the same registry value. A folder added to the user `PATH` after logon (a new
`nvm-windows` install) is in neither until the next logon. The engine's git there is the first on
that `PATH` as well, and `launch_search_path()` drops the empty and relative entries the same way,
a drive-relative one (`C:bin`, `\bin`) among them; a UNC path is absolute and stays. This was read
in the code and not run on Windows.

## Consequences

- A unit written before this change keeps its `PATH` line until `soyeht service install` writes
  it again (the seam rewrites a definition whose bytes differ).
- If the probe fails and nothing is remembered, the login-started engine uses the manager's
  `PATH`, which can lack `~/.local/bin` where the old fixed list had it. The engine logs the
  failure by kind (`engine.launch_path_probe_failed`), and a rescan asks the shell again. The
  window-started engine falls back to the window's `PATH` in the same case.
- A window started from a terminal inherits that terminal's `PATH`, which can hold a folder that no
  startup file and no session names (an `export` typed there). The engine that window starts finds
  it and the one started at login cannot: nothing the unit can say would tell it. A window opened
  from the desktop (or started through the user manager) has the manager's `PATH`, and then the
  two engines are the same.
- A start at boot with lingering, before any session, has the manager's default `PATH`; the probe
  supplies the rest.

## Verified

On Ubuntu 26.04 (arm64), with a harness folder under a fake `~/.nvm` added by `~/.bashrc` as `nvm`
does: the engine the units started at login and the engine a window started through the user
manager remembered the same launch `PATH` (`launch-path`, byte for byte), with the `~/.nvm` folder
in it. The old fixed `PATH`, put back by a drop-in, left out the system folders the user manager has
(`/usr/local/sbin`, `/usr/sbin`, `/sbin`, `/usr/games`, `/usr/local/games`, `/snap/bin`).

Two tests put a fake `wt` (and `npx`) in a folder that only the launch `PATH` names, with a process
`PATH` that lacks it: `tasks::worktree::tests::wt_is_found_on_the_launch_path_when_the_process_path_lacks_it`
runs it through `wt_on`, and `readiness::tests::wt_and_npx_are_found_on_the_launch_path_when_the_process_path_lacks_them`
asks `tool_found_on`; both find it with the launch `PATH` and not without. The port scanner finds
`lsof` at its first scan, not when the Core opens (finding it can wait for the login shell).

## Not verified

Windows (the task's environment was read in the code, not run), and a real `nvm`: a slow
initialisation that makes the probe miss its five seconds is covered by the remembered `PATH`
only from the second start on.
