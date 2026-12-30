# Contract 13 · The service seam

Status: v1. Decision: ADR 0114. Systems: macOS (launchd), Linux (systemd user unit), Windows
(Task Scheduler). Code: `engine/soyeht-service`, used through `soyeht service`.

An installed Soyeht starts its engine and its process supervisor (`soyeht-ptyd`) when the
person logs in, keeps them running, and lets the installer, the uninstaller and the app register
or remove that start. This contract says what is registered, by whom, what the app does when it
finds no engine, how a failure is restarted, where the logs go, what an uninstall leaves, and
how two profiles live on one machine.

## 1. What is registered

Two services per profile, both for the logged-in user (never the whole machine):

| Component | Program | Arguments |
| --- | --- | --- |
| `ptyd` | `soyeht-ptyd` | `--data-dir DIR` |
| `engine` | `soyeht-engine` | `--profile NAME --data-dir DIR` |

`NAME` is `dev` or `prod`; `DIR` is the profile's data directory (ADR 0112). The profile is an
argument, not an environment variable, because a Windows scheduled task cannot set one and a
service must not depend on the environment it happens to be started from. `--data-dir` is always
written out, so a definition says where its data is without a program having to compute it.

The programs sit in one folder, the installer's choice, named by `--programs` (default: the
folder of the `soyeht` program that runs the command). A definition holds absolute paths. The
folder may be anywhere an installer puts programs (`/usr/bin`, `/usr/local/bin`, `/opt/soyeht`,
`~/.local/bin`, `C:\Program Files\Soyeht`) and needs no "next". It is refused only when it is a
place of the legacy app: inside one of its programs or one of its data folders, matched as whole
folder names without regard to case (so a `.next` folder beside a legacy name is fine). The error
names the place it matched. The list is `contracts/legacy.json`, generated for Rust and Python;
no guard keeps a copy. The
data directory is the other way round: it must carry "next".

**Names come from `contracts/profiles.json`** and nowhere else:

| System | What | Dev | Prod |
| --- | --- | --- | --- |
| macOS | launchd label, and `<label>.plist` in `~/Library/LaunchAgents` | `launchdLabels` | `launchdLabels` |
| Linux | user unit file in `$XDG_CONFIG_HOME/systemd/user` (else `~/.config/systemd/user`) | `systemdUnits` | `systemdUnits` |
| Windows | task name in Task Scheduler | `windowsTasks` | `windowsTasks` |

Every name carries "next" (ADR 0112); the generator refuses one that does not, and so does the
renderer. A name or a place of the legacy app is refused before anything is written
(`soyeht_service::guard`).

## 2. What each system is told

| | macOS | Linux | Windows |
| --- | --- | --- | --- |
| Start | `RunAtLoad` | `WantedBy=default.target`, enabled | `LogonTrigger` for this user (its SID) |
| Restart | `KeepAlive` (however it ended, while the program exists: `PathState`), `ThrottleInterval` 1 s | `Restart=always`, `RestartSec=1`, `StartLimitIntervalSec=0`, except the exit statuses of the next row | `RestartOnFailure`, every minute, up to 999 times |
| Program gone | `KeepAlive` `PathState` on the program: launchd stops restarting it (see section 5) | `ConditionPathExists=` skips a start at login; `RestartPreventExitStatus=69 203` (and `SuccessExitStatus=69`) stops the automatic restart of a running unit, which the condition does not (ADR 0121, section 5) | none |
| Order | none: the engine reconnects | engine `After=` the supervisor (never `Requires=` or `Wants=`, ADR 0136); `soyeht service start` and `install` of the engine alone start the supervisor first when it is registered, idle and its lock is free, and a hand-run `systemctl --user start` of the engine unit does not | none: the engine reconnects |
| Stand-in for a login shell | `PATH` with the system and user tool folders, `HOME`, `USER` | none: the user manager's own environment (ADR 0135) | the user's own environment (ADR 0135) |
| Log | `StandardOutPath`/`StandardErrorPath` = `logs/<component>.log` | `StandardOutput=append:` the same file | the host appends the program's output to the same file (section 6) |
| Limits | `ProcessType` Interactive | none | no time limit; one instance; runs on battery; normal priority |
| Account | the user's launchd domain: `gui/<uid>` if it exists, else `user/<uid>`; `status` checks both, and `stop` and `uninstall` unload from both | the user's manager | interactive token, least privilege |
| Listed as | `AssociatedBundleIdentifiers`: the Mac app of the same profile (`appIds.macos`), so Login Items names the app; macOS honours it only when program and app are signed by one team, so not in an ad hoc build (ADR 0114, amendment) | the unit's description | the task's name |

**The `PATH` of a program that no window started.** The engine gives its agents the `PATH` that
the person's interactive login shell has (`launch_path`, asked at start, remembered in the data
directory), so a harness under `nvm`, `~/.npm-global` or `~/.local/bin` is found however the
engine was started. That shell starts from the `PATH` the engine was started with, so the unit
leaves it alone: it names no `PATH`, and the engine starts with the one the user's manager has,
which is the one the person's session gave it, as the window's own start does (ADR 0135). The engine's own lookups of `wt`, `git` and `lsof` use that same launch `PATH`, not the process one. A Windows
task names none either; the engine there reads its own process `PATH` (there is no login shell),
which is the account's at logon. launchd starts a program with almost none, so the Mac agent names
the system and user tool folders, under the shell's answer.

`StandardOutput=append:` needs systemd 240 or later (Ubuntu 20.04 and later, Debian 10 and later,
Fedora 30 and later). An older systemd ignores the line and the output goes to the journal
(Ubuntu 18.04 and RHEL 8 are in that case).

The text of each file is rendered by one pure function, `soyeht_service::render(system,
&Definition)`, tested on every system. A Windows task file is UTF-16 with a byte order mark, the
encoding Windows writes when it exports a task.

The engine does not require the supervisor: restarting the supervisor must not restart the
engine, and stopping the engine must not end the supervisor, since the supervisor holds the
terminals (ADR 0108).

## 3. Who registers

Today the seam is called by the `soyeht service` command, by `scripts/install_dev.py`, by the
Mac app (ADR 0120), by the Linux and Windows desktop app (ADR 0136) and by the Windows installer
(ADR 0123). The Linux packages leave the registration to the person or to the app (ADR 0121); the installer of the server archive registers, because the person who runs it is the consent (ADR 0121, amendment).

**The installer** is to register, with the person's consent to install: it copies the programs and
runs `soyeht service install --programs DIR`. The Windows installer asks with a box, unchecked by
default ("Start Soyeht when I log in"), and registers nothing when it stays unchecked. **The uninstaller** is to run `soyeht uninstall`
(`soyeht uninstall --delete-data --yes` when the person chose to delete their data) before it
removes the programs. **The app** registers only when the person asks, for a copy that was not
installed by an installer (an unpacked archive, a package manager that runs no script, a dragged
app). It never registers silently, since macOS tells the person about every new background item
and Windows lists the task. The Mac app asks once at first launch and keeps a "Start Soyeht"
button in its setup list; it runs the `soyeht` of its own bundle with `--programs` set to the
folder of its own programs. The Linux and Windows window does the same with the `soyeht` beside
its own executable (ADR 0136): when the engine is one it may start itself and the services are not
registered, it asks once, under the top bar, "Keep Soyeht running in the background?" with "Turn on"
(`service install`) and "Not now" (remembered in the device's own choices, so it is not asked
again), and the Setup panel of Preferences keeps the switch "Start Soyeht at login" for good. The
switch registers with `service install` and unregisters with `service uninstall`; the second stops
the engine and the supervisor like any uninstall (section 7), which ends the terminals running
then, and the window says so beside the switch. The window then starts an engine of its own, since
nothing is registered, and does not take the uninstall record the switch left for an uninstall by
someone else. A registration with only some of its services (a deleted file) shows the switch off with a line that says so, and turning it on repairs it. The words of the question are `x-clientPolicy.texts`, which the Mac reads too. The window repairs a full registration whose programs moved (or belong to another copy) when it opens: it asks `service status --programs` and, when all services are registered and at least one is not current, runs `service install` once in the background, leaving running programs alone (a failure is logged by its kind and leaves the setting on). All of them run the same command, which is idempotent: a registration
that is already in place is rewritten; a program that runs is left running with the definition it
started with, and the new text applies when it is next loaded (`service stop` then `service start`,
or the next login). A launch agent that is loaded but idle is loaded again at once.

**An app that moves.** A definition names the programs by path, so a caller that can be moved
asks `service status --programs DIR` (each service then carries `"current"`: its definition on disk
is, byte for byte, what `install --programs DIR` would write) and runs `service install` only for
a service that is registered and not current. The Mac app and the Linux and Windows window do so
at every launch (the window leaves a partial registration to the person, as above). This repairs
the registration of an app dragged from Downloads to Applications, and leaves a right registration
alone: a person who ran `service stop` does not find the services started again by the next
launch, and the system announces no new background item. `install` itself writes a definition file
only when its bytes differ from what is there. The released Mac app registers only from `/Applications` or
`~/Applications`, and not from a disk image, a translocated path or any other folder, which are gone
when the image is ejected or the app is moved (ADR 0120, "Amendment: where the app may run"). A program that
runs when its folder moves keeps running; if it ends before the repair, the system cannot restart
it from the old path.

A caller also compares how many services are registered with how many it expects: one missing
(a deleted file, a half-finished install) is stale like a changed path. A service that is
registered and current but not running is not started by the caller at launch; it offers the
person a start (`service install`, which loads an idle job and leaves a running one alone).

The commands, all printing the state of the services after they ran as JSON
(`{"services": [{"component", "name", "registered", "running"}]}`):

| Command | Effect |
| --- | --- |
| `soyeht [--profile P] service install [--component C] [--programs DIR]` | Writes the definitions, registers and starts them (supervisor first). A component whose program already runs, which the window starts when nothing is registered, is registered and not started: the program holds a singleton lock in the data directory (`engine.lock`, `ptyd.lock`), and a second copy would fail on it and be restarted for ever, so the logon trigger starts it next time. Ask the lock, never the service manager. |
| `soyeht service uninstall [--component C]` | Stops (engine first), unregisters, deletes the definitions. Data and logs stay. |
| `soyeht uninstall [--delete-data [--delete-projects] [--yes]]` | `service uninstall` of both components, and with `--delete-data` the profile's data directory too (section 7). |
| `soyeht uninstall --list-windows` | Says which windows of the profile are open, and changes nothing (section 7). |
| `soyeht uninstall --list-projects` | Says where the project folders are and how many there are, and changes nothing (section 7). |
| `soyeht service start [--component C]` | Starts what is registered and not running (a component whose program holds its singleton lock counts as running, as for `install`). Fails with "not registered" otherwise, and on every system with "the program ... does not exist" when the program (or the Windows service host) is gone (systemd would skip the unit, launchd would not run the agent, and Task Scheduler would report success without starting it). |
| `soyeht service stop [--component C]` | Stops what runs (engine first), including a program holding its singleton lock that the service manager did not start. Stays registered. |
| `soyeht service status [--component C] [--programs DIR]` | Reports. Changes nothing. With `--programs`, each service also says whether its definition is current for that folder. |
| `soyeht service render --system S --name N [...] -- PROGRAM ARGS` | Prints the file for explicit values without touching the system. For scripts that start disposable services. |

`registered` means the system will start it at login: the definition is in place (macOS), the
unit is enabled (Linux), the task exists (Windows). `running` means it runs now (the service
manager says so or its program holds its singleton lock).

A service manager that gives no answer is an error, never a no: with a unit file in place and no
user manager to ask (a shell without `XDG_RUNTIME_DIR`, `sudo -u`), or a Task Scheduler question
that prints neither of its two words, `status` prints a sentence and exits with a non-zero status.
With no unit file nothing is asked: that service is not registered.

A command that changes something acts first and reports after. When it worked and only the report
could not be made, it exits with 0: the report then has a `"warning"`, the sentence with the reason,
and its states are what the app's own files say (`registered`: the definition is in place;
`running`: the program holds its lock, which one that was just started may not yet). On Windows
`start` runs the task without knowing whether it runs (the scheduler starts no second one), and
`stop` ends it, and fails only when the program is still there. On Linux the tool that does not
answer is the one that would act, so the command itself usually fails; one that worked is reported
this way on every system.

## 4. How the app finds an engine

The Linux and Windows app does this (ADR 0102, ADR 0136). The Mac app has no start of its own
(section 9): it runs `soyeht service install` when the person says so (section 3), and connects
with its backoff once the engine listens.

The endpoint is the truth: the socket of the data directory (Windows: the endpoint file, ADR
0108). The app never asks a service manager whether an engine runs. When a connection fails
because nothing listens, and no uninstall left its record since the window opened (section 7):

1. Under that lock, if all of the profile's services are **registered** (`service status --programs`),
   the app repairs and starts them with `service install` when any service is not current for this
   copy's programs, or asks for them to be started (`service start`) when current, and waits for the
   endpoint as ADR 0102 does. It starts no program of
   its own. A window that cannot ask (no `soyeht` beside it) counts the service as not registered.
   If only **some** of the services are registered, the app starts nothing of its own, since its programs would run beside a unit that starts at the next login and fails on their lock; it says so and how to repair it (turn on Start Soyeht at login, or `service install`).
2. If it is **not registered**, the app falls back to ADR 0102: it starts the supervisor and the
   engine detached from the folder of its own executable.
3. If the request in step 1 is **refused** (`service start` or `service install` fails: the programs are gone, the
   service manager does not answer), the app falls back to step 2, logging
   `desktop.service_start_failed` (or `desktop.service_repair_failed`). If the request is **accepted** and the engine does not answer
   in time, the app shows that and does not fall back: an engine of its own beside a service that
   is starting would make the service fail on the engine's lock and be restarted every second.
   A refused request that leaves the unit enabled and loaded for the service manager to start
   later has the same risk; it is accepted for the sake of an app that works when the service
   manager does not.

One window at a time makes this decision (the `desktop-start.lock` of ADR 0102); another looks for the lock at every poll and takes it when the winner lets go, and waits for the endpoint at most 180 seconds (two `serviceCommandMs` and two start waits, derived from the policy) for a winner that holds it that long. An explicit endpoint (`SOYEHT_ENGINE_SOCKET`) is left alone, as before.

## 5. Restart policy

The system restarts each program after any end, one second later (a minute on Windows, the
shortest Task Scheduler allows), with two exceptions on Linux: exit status 69, with which a
program ends because its own file is gone, and 203, which systemd gives when it cannot execute the
program. 203 is a permanent stop and not a retry: a program that could not be executed at that
moment (being written in place, or missing between a removal and an install) stays down until the
next login, `soyeht service start` or a window's autostart starts it again.
The engine stopped alone keeps every terminal: the supervisor
runs on, and the new engine adopts the processes. The supervisor lost alone costs the terminals
the time to restart; the engine reconnects as it already does. On Windows a task that ended
with exit code 0 is not restarted until the next logon, and neither is a task whose 999
restarts are spent.

The engine ends itself on purpose in one case besides a failed start: it finds its Core lock poisoned
by a panic, logs `engine.core_poisoned` and exits with code 70 (ADR 0159). Every definition above
restarts a program that ends with a failure code, so the engine is back after the restart delay.

On the Mac, launchd can still be removing a job for a moment after `bootout`, and then refuses a
new `bootstrap` with error 5 ("Input/output error") or 37 ("Operation already in progress"). The
seam tries again up to four more times, 0.2 s, 0.4 s, 0.6 s and 0.8 s apart (about two seconds),
and only for those two errors; any other failure is returned at once.

**A program that is gone** (the app was dragged to the Trash, or the programs were deleted) does not
leave a failing restart loop on the Mac: the agent's `KeepAlive` is `PathState` on the program, so
launchd keeps it alive only while the file exists. At the next login `RunAtLoad` tries once and
the start fails once; after that nothing runs and nothing is retried. When the program comes back
(an app dragged back, or installed again) launchd starts it by itself. `soyeht service start` of
an agent whose program is gone fails with "the program ... is missing", as on Linux, instead of
loading an agent that cannot run. `soyeht uninstall` is still the way to remove the registration.
On the Mac, a program that is already running when its file is deleted ends itself (ADR 0130): the engine and the
supervisor look at the path they were started from every 10 seconds, and when it is missing three
looks in a row they exit (status 69, which launchd's `PathState` does not restart while the file is
missing), so the agent stays loaded, idle and inert.
On Linux they do the same when a package is removed or the folder deleted, and first remove the
person's units that named the missing programs (`soyeht_platform::program::unit`: the unit and its
`default.target.wants` link, only for a unit of the app whose program was in the same folder and
is gone). They do not look on a timer there: the kernel reports the change (`inotify`) and only
then do the three looks run, so a folder above the programs' folder moved away is not noticed.
Nothing restarts them. Each program then runs `systemctl --user daemon-reload` (with a deadline
of 30 s, never under the Core lock), so the manager forgets the removed units, a unit installed by
an earlier build without `RestartPreventExitStatus=` included. The program then asks the manager
for the load state of the unit it runs as (the last name of its control group): when that is
`not-found`, it exits with status 0, so the unit ends `inactive` and `systemctl --user --failed`
does not list it. A unit with no definition has no `Restart=` and no command, so this cannot start
the missing program again. In every other case (the manager still has a definition of the unit,
the program runs as no unit of the app, or the manager does not answer) it exits with status 69,
which the unit does not restart. A condition is not enough: systemd does not apply `ConditionPathExists=` to
its automatic restarts, and a unit whose files were only deleted was started again every second.
When the manager cannot be asked (no user bus), the program logs `program.reload_failed` and
exits with 69: a unit of the current text stays loaded and inactive until the next reload or
logout, and one installed without that line is restarted every second until then. A package
removal therefore ends the person's running terminals and agents too, about a minute later.
An app update that replaces the bundle briefly removes the program. Whether launchd's `PathState`
watch re-arms and starts the program again when the bundle is replaced by a rename (how an update
or a drag over the old copy does it) is **untested**: it was not run, and this contract does not
promise it. The recovery that does not depend on it is the app's "Start Soyeht" offer, shown
whenever the services are registered and right but the engine does not answer, whose action is
`service install`.

*Manual check (not run: it needs a real login session and registers services, which was not done
on the machine where this was written).* Install the production app, say yes to the background
start, then `launchctl print gui/$(id -u)/com.soyeht.next.engine` shows `state = running` and a
`keepalive` with the program path. Move the app out of Applications: within about a minute the engine
and the supervisor exit by themselves (ADR 0130) and do not come back, and `soyeht service start --component engine` from the moved app's folder reports the
program missing for the old path. Move the app back: the engine starts without any command.

A program started by hand while its service is registered fails on its lock and the system
restarts the service, which fails again each second. Stop the service first (`soyeht service
stop`).

## 6. Logs

The two programs append to `logs/engine.log` and `logs/ptyd.log` in the profile's data
directory, the files the app's own start writes (`process::detached::spawn_service`). The folder
and the files are owner-only. Each program bounds its own file (16 MiB, four rotated files), and
never waits for it: lines the disk is too slow for are lost, and a line says how many.
`soyeht service install` creates them, since neither launchd nor systemd makes a folder.

A Task Scheduler task cannot redirect output or hide the console of a console program. The task
therefore starts `soyeht-service-host`, a Windows-subsystem program (no window of its own), as

```text
soyeht-service-host --log FILE -- PROGRAM [ARGUMENT]...
```

The host starts `PROGRAM` with a hidden console and its output appended to `FILE` (the same call
the app's own start uses, without leaving the task's job), waits for it, and exits with its exit
code. The host passes the program's exit code on whole; its own are 2 (a command line it does not
understand), 3 (a log it cannot write to) and 1 (a program it could not start, with the reason in
the log). The task so runs as long as the program does, a failure reaches `RestartOnFailure`, and
ending the task ends the program. The host must sit in the folder of `--programs` on Windows;
`install` refuses a missing host like a missing program. A host that cannot start the program
ends with 1 and writes the reason into the log.

## 7. Uninstall

`soyeht uninstall` is the one command a person or an uninstaller runs. It stops the engine and
the supervisor of the profile, removes their registration and the definition files the seam wrote
(`service uninstall` of both components), and prints the state of the services and
`"dataDeleted"`. It works on all three systems and never connects to the engine. Stopping the
supervisor ends the person's terminals.

**On a Mac it also removes the power helper**, the root daemon that keeps a laptop running with its
lid closed, after the services are stopped: contract 27, section 4, says what it runs, what it deletes
and what it says when something stays.

**It also ends a program that no registration covers**, the copy the Linux and Windows window
started (section 4, step 2). Before anything is ended it leaves a file `uninstalled` in the data
directory. After a component is unregistered, the engine first, a program that still holds its
singleton lock is asked to end: it wrote its process id into the lock file when it took the lock,
and the id is read only while the lock is held, twice, so that an id left by a program that ended
is never used (ADR 0131). Unix sends the stop request: the engine stops cleanly, the supervisor
(no handler) ends at once with its terminals. Windows ends the process, and its children with it.
The command waits up to ten seconds for the lock to be free before it asks the supervisor, and
tries every component, to unregister it and to end its program, whatever happens to the one before. A program that does not end, that cannot
be asked, or that holds the lock with no id (one of an older build) makes the command fail once
both were tried; the registrations that could be removed are removed by then.

**Typed in a Soyeht terminal, it runs on its own.** Ending the supervisor closes its terminals,
which ends a command typed in one of them, and on Linux systemd ends everything in the unit of a
program it stops. So `soyeht uninstall` first looks at what it is in: its control groups name a unit
of the profile (Linux), or a process that holds the supervisor's or the engine's lock is above it (a
command an agent runs is below the engine). When either is so, it does there what can be refused or
asked (the service manager answers, the deletion and app checks, the `--delete-data` confirmation),
says that the terminal will close, that a message says how it ended and where the details are kept
when no message can be shown (a server with no desktop) or it does not finish, and starts the same
command with
`--after PID --log FILE` outside what is about to end:

- **Linux, in a unit:** a transient unit of the person's manager (`systemd-run --user --collect`,
  unit `soyeht-next-uninstall-PID`), given the command's `XDG_CONFIG_HOME`, `XDG_DATA_HOME` and
  `XDG_STATE_HOME`. A shell with no user bus cannot do this: the command says that the service
  manager cannot be reached and that nothing was changed. (A new session is not enough: `setsid`
  does not leave a control group.)
- **Linux with a supervisor the window started, and macOS:** a program in a session of its own
  (`soyeht_platform::process::detached`). On the Mac `launchctl bootout` of the supervisor ends the
  supervisor's process group (`launchd.plist(5)`, `AbandonProcessGroup`), which a terminal's shell
  and this run are not in; the run has no controlling terminal, so closing the pane sends it
  nothing. That launchd leaves it running has not been run on a Mac.
- **Windows:** what a terminal starts stays in the job the supervisor holds it in, so the command
  does not start anything: it says to run it from a terminal outside Soyeht, and changes nothing.

The run waits for the command to end, then five seconds so the message can be read, and uninstalls.
A window of the profile that is open (the terminal is often shown in one) is waited for, for up to
five minutes, and the command says to close it; one that stays open is refused as for any
uninstall, and nothing changes.
It says how it ended in a message of the system, also when nothing was left to say
(`uninstallDoneTitle`), since the terminal it was typed in is gone. Its log is the one below.

**The logs of the runs that uninstall on their own** (for a window, or handed over from a terminal)
are files of their own in `soyeht-next-uninstall/` under the person's log folder, outside the data
they delete, holding what the run printed. A run that finished, with nothing in `"leftBehind"`,
removes its log, and the folder when it is then empty: after its message was raised, when it had
something to say (a machine that still lists this computer, what was left alone, a warning, or, for
a terminal's run, that it is done), and at once when it had nothing. When no message can be raised
(no dialog tool and no notification service), the log stays: it is then the only way to tell the
person, and only a later uninstall removes it. A notification returns once it is queued, so nothing
says it was read: where only a notification could say that a machine still lists this computer, or
that something was left alone, the log stays too and the notification names the file; one that only
says the uninstall is done removes it. A run that did not finish, or left something behind,
keeps its log, and its message names the file. On Windows, the detached child runs without an open
log handle and writes the log file only when a failure or unread message must stay, so a successful
run leaves neither log nor folder behind. Every uninstall of a profile that finishes, typed
at a terminal included, also removes the logs that earlier runs of that profile kept.

`ptyd.sock` and `ptyd.sock.secret` go when the supervisor ends in order: its program is gone, or
it is asked to stop (`SIGTERM`, as `systemctl --user stop` and `uninstall` do on Linux and the
Mac); the engine removes `engine.sock` as it stops. Windows ends a task without asking the
program, so the endpoint files stay there until the next start replaces them.

**Outside a Soyeht terminal, a service manager that cannot be reached never stops an uninstall.**
On Linux, when `systemctl --user show-environment` fails (WSL or a container without systemd, a
plain ssh login with no lingering), `uninstall` and `service uninstall` ask it for nothing. With no
unit file of the profile there is nothing to ask; with unit files, the command removes them and
their `default.target.wants` links itself, and says that the manager drops the units when it next
starts. A manager that runs and could not be reached still has the units loaded and starts an ended
program again after the units' restart delay, so when a unit file was there or a program was
ended (a repeated uninstall finds no unit file any more), the command waits three times that delay
and fails when a program holds its lock. When the manager is reachable, any dangling `default.target.wants` link
is removed even if its unit file is already missing. Inside a Soyeht terminal the hand-over needs
the manager: with a unit file there and no answer, nothing is changed. **A failed uninstall leaves no record:**
when a registration could not be removed or a program could not be ended, the file `uninstalled`
(below) is removed again, so no program runs, or is started by its registration, under one.

**An open window does not start them again.** Before anything is ended, the command writes a file
`uninstalled` in the data directory, holding a value that no other uninstall writes. `service
uninstall` writes it too, for one component as well (`--component engine`): an open window must not
start the engine again. A window reads it when it begins and the window's start of the engine (section
4, step 2) does nothing when it is new or changed since, saying that Soyeht was uninstalled; a file
that was already there is the baseline, so a window opened after an uninstall starts afresh. The
start does nothing either when the engine's lock file it had an engine with is gone (`--delete-data`),
unless the folder cannot be looked into. Only `service
install` removes the file; a window never does.

**Data stays by default.** The programs, the data directory, the database and the logs are left
alone, and so are the two files the programs locked (`engine.lock`, `ptyd.lock`), which hold no
data and nothing reads while no program holds them. `soyeht uninstall --delete-data` also deletes the profile's data directory (workspaces,
transcripts, settings and logs), and only after the person types the profile's name at the prompt;
`--yes` confirms for a script (`--yes` alone is refused).

**The project folders are the person's.** The folders Soyeht made under `projects` (ADR 0166), with
whatever is in them, stay when the data is deleted; only `--delete-projects`, which goes with
`--delete-data`, takes them. The folder is the one the data directory's listing gives, whatever the
case of its ASCII letters (a Mac and Windows answer to `projects` for a folder spelled `Projects`),
and so is the data of another profile inside this one. Without `--delete-projects` it is spared
without a look at what is in it; after the deletion, one with nothing in it (a `.DS_Store` aside) goes
by a removal that cannot take what is inside, so a project made while the programs were stopping
stays. `--list-projects` prints `{"projects": {"path", "folders"}}`, or `null` when there is
nothing in it, which is what the two sheets ask before they offer the box "also delete my project
folders", unticked. The prompt says whether they stay, and the report names the folder that stayed
(`"projectsKept"`). The Windows uninstaller keeps them and its question says where they are. Folders
kept this way are not the app's data: they do not keep the Mac's voice provider keys.

**What an AppImage unpacked and left** goes with every uninstall on Linux, data kept or not. Where
the AppImage cannot mount (`--appimage-extract-and-run`, a system without FUSE), its runtime unpacks
a copy of the programs into `appimage_extracted_<sum>` below `TMPDIR`, else `/tmp`, and removes it
when the program ends; a kill of the whole control group (a logout, a shutdown, `systemctl stop`)
ends the runtime too, and the folder stays. The uninstall removes each such folder that is this
person's, not a link, and holds this product's `usr/lib/soyeht/BUILD_ID`, except one that a process
of this person still uses: its program is inside, or its environment names the folder in `APPDIR`.
The window of another profile is such a process (its programs run from the copy and name the
folder), and so is a run started from the folder itself; their runtime removes it when they end.
When the processes cannot all be read (more of them, or a longer environment, than the run reads),
none of these folders is removed, and the report names each of them as left behind.

**The machines this computer paired with** (contract 22) go with the data too. Two things are kept:
here, the access to each (its device key and token), and there, this computer's entry in that
machine's list of devices. `machines.json` in the data directory lists the machines
(`x-clientPolicy.savedMachines.file`); Linux and Windows keep each access inside that file, so it goes
with the directory, and a Mac keeps it in the Keychain, service `pairedCredentialService` of
`contracts/profiles.json`, account `pairedMachineAccountPrefix` and the machine's id. That one
service holds both profiles' items, so it follows the voice keys' rule: when no other profile has
data left, all of its items are deleted; while one has, only the items of the machines this
profile's file lists.

The entry on the other machine is removed by the window, because only it can speak to that machine
as this device. Once `soyeht` has accepted the deletion (one it refuses then changes nothing
anywhere), the window asks every paired machine, all at once, to revoke this computer, as removing a
machine does (contract 22, section 5), and waits no longer than
`x-clientPolicy.savedMachines.leaveMs` for all of them together. A machine that revoked it is taken off `machines.json`. One that did not answer
stays on it, keeps this computer in its list until it is revoked there, and is never waited for
further. `soyeht uninstall --delete-data` reads the file before it deletes it and names those
machines in `"stillListedOn"`; the run a window started says them in its message.
A machine's name is the other computer's own word, so it is read without control or hidden
characters and cut to 64 characters, and one run names at most 32 and counts the rest.
From the command line, with no window, no machine is asked: every paired machine saved is named.
**A refusal after the hand-over does not undo this.** The run that uninstalls starts only once the
window has ended, and it can still refuse or stop part way: the window did not end in time, another
window was opened, the check it repeats failed, or the removal itself did. The app and what was not
removed stay, but the machines that had already answered no longer list this computer and are no
longer saved, so the person pairs them again. The window gives that run the names of the machines
saved when it asked (`--saved-machine`, and `--saved-more` for the number it does not name), and
its message and log name those that are gone from `machines.json` (`uninstallMachinesLeft`,
`uninstallMachinesMore`). When the file cannot be read by then, they say that some may be gone
(`uninstallMachinesMaybeLeft`).

The Windows uninstaller runs the command line, so on an installed Windows copy every paired machine
keeps the entry. An engine that asks for the person's code refuses the computer's node for 24 hours
after a revocation (contract 22), a new install included. A machine reached by `ssh` keeps no device
entry and nothing of an access. If `machines.json` cannot be read, the report says in
`"leftBehind"` that a paired machine may still list this computer and, on a Mac while the other
profile has data, that the access kept in the Keychain was left. Keeping the data keeps all of
this.

**The Mac app keeps some of its data outside the data directory**, and `--delete-data` removes it too
when the data directory is the profile's own (`soyeht_service::remove_mac_app_data`): under the
person's `Library`, the preferences (`Preferences/<bundle id>.plist`, told to the system with
`defaults delete`), `Caches`, `HTTPStorages`, `Cookies`, `WebKit` and
`Saved Application State` of the profile's bundle identifier, and the Keychain items of the voice
provider keys (`macVoiceKeyService` of `contracts/profiles.json`, one service for both profiles, so
they go when the other profile has no data left). A Mac app that is running writes some of it back
when it quits, so quit it first. On Linux and Windows the same things are inside the data directory.

`defaults` and `security` work on the account's own settings and Keychain whatever `HOME` says, so
they run only when the home folder of the run is the one the user database names for the account. A
run with another `HOME` (a test, a script) leaves them alone and the report says so in `"skipped"`.
The keys and the paired access are deleted from the account's login keychain only, one item a call,
until `security` exits
with 44 (no item); its message is in the person's language and is never read. What could not be
removed does not stop the rest: the report is printed with `"leftBehind"`, which names each thing and
why, and the command exits with status 1. When another profile has data and a paired machine's
Keychain item could not be removed, that machine is kept in `uninstall-machines.json`, which only an
uninstall reads, so a second run knows which items to try again. Running it again tries them again.

**What `--delete-data` leaves on purpose:** this computer's entry on a paired machine that was not
asked or did not answer (above); the project folders, unless `--delete-projects`; the
programs (the installer's); the models an earlier build of the Mac app downloaded into
`Library/Caches/qwen3-speech`, a folder that is not named after the app and that it no longer loads
from (ADR 0083; the models it downloads now are in the data directory, and a model's row offers to
remove the old copy); what
`npx` and `uvx` cache for the adapters; the records the agents keep in their own folders (`~/.claude`,
`~/.codex`, ...), the git branches, worktrees and commits made in the person's repositories; the
privacy permissions macOS granted, and a Windows firewall rule the person allowed (only an
administrator can remove one).

**The order is: check, confirm, unregister, wait, delete.** The check (`plan_removal`) changes
nothing and runs first, before the prompt and before any service is touched, so a deletion that
would be refused leaves the services registered. After the services are unregistered the command
waits up to 15 seconds for the engine and the supervisor to stop answering on their endpoints; if
one still does (it does not end when asked, above), it deletes nothing and says so, and the command
can be run again.

**Only the profile's own folder is deleted.** Every check reads canonical paths
(`soyeht_platform::fs::canonicalize`), and the directory must be the folder `contracts/profiles.json`
names for the profile below the system's folder for application data. So `--data-dir` pointing at
anything else, however its name reads (`nextcloud`, `~/Documents/nextjs-app`), is refused, and so is:

- the legacy app's folders, however they are reached (a link or an alternate spelling resolves to
  them first), and any path that is relative or has a `.` or `..` component;
- a data directory that is itself a link;
- a folder that holds the home folder, however the home is spelled.

A link inside the directory is removed, never followed (on Windows a link to a folder is removed
as a folder). The data directory of another profile that lies inside this one (Dev is inside
prod's) is kept, so deleting prod's data leaves Dev's; a folder above the deleted one, below the
system's folder for application data, goes too once it is empty.
Programs are the installer's to remove, since it chose where they are, except for the two below. The
command touches only the names and the directory of its own profile (`--profile P`), and never a
name or a place that lacks "next".

**Where a person finds it.** "Uninstall Soyeht…" is in the Mac app's menu, when the app carries its
command line (a development build does not), and in the Setup page of the Windows and Linux app
(Preferences > Setup), for this computer only and not in a developer's own build. The Mac's item
opens the window when it is closed. It asks "Keep my data" (the primary answer) or "Delete my data",
with the words of `x-clientPolicy.texts`, and says how many terminals and agents are running, which
it ends. A Windows copy that the installer made opens the
installer's uninstaller (`unins000.exe` beside the program), which asks the same; one that cannot be
opened is said in the window. A copy that no installer, package or AppImage made says that its
program files stay.

**One window at a time.** While it runs, a window of every client holds the exclusive advisory lock
(`flock` on macOS and Linux, `LockFileEx` on Windows) of a file of its own in `windows/`
(`x-clientPolicy.windowMarks.folder`) of the data directory, named by its process id: the Linux and
Windows window from Rust, the Mac app from `apps/shared` (`WindowMark`). Where the file system has no
locks, a mark counts while a window program runs under its id (`x-clientPolicy.windowMarks.program`, or
the profile's Mac app). `soyeht uninstall
--list-windows` says which are open and changes nothing. The uninstall refuses while a window of the
profile other than the one that asks is open, naming its process and changing nothing: the window
looks before it quits, and the command looks again once it has waited for that window and had its
confirmation, right before the first change, so a typed `soyeht uninstall` refuses too. A window
opened after that look is not seen. The Mac app also looks for another running copy of itself (the
same bundle identifier) before it starts the command.

**The Windows installer's uninstaller** follows the same rule: nothing ends a window that may hold
unsaved text without the person knowing. The window that opened it from its button closes itself. It
waits a few seconds for the windows of the install folder and, while one stays, asks Retry or Cancel,
saying that text not saved in it would be lost; Cancel changes nothing. A silent run asks nobody and
ends them by force. It then runs `soyeht uninstall`; when that fails it ends the programs of the
folder and runs it again, so that the power settings keep-awake changed are put back, and only then
removes the login tasks by name.

**A window that uninstalls itself** runs the program that sits beside it (or inside the Mac app) as
`soyeht uninstall [--delete-data --yes] [--remove-app] --detach --after PID`, `PID` being its own,
and quits. `--detach` first refuses what the run would refuse (the deletion check, the app check), so
the window can still say so; then it starts the same command without `--detach` as a program of its
own (`soyeht_platform::process::detached`, started in the temporary folder, away from what it
deletes) and returns. That program waits for `PID` to end, at most 60 seconds, so nothing writes the
data back while it is deleted, and then runs the steps above. It has no terminal, so it asks nothing
and shows what did not work in a message of the system: a window that stayed open (nothing changed),
an uninstall that did not finish (and, once it had begun, that part of it was done), data that stayed behind (`leftBehind`), what was left alone
(`skipped`), the computers that still list this one (`stillListedOn`), or app files that could not be
removed. The message stays until the person closes it. On
macOS and Linux the command that shows it is given a day, and a tool that reaches that deadline is not
followed by another; the box of Windows has no deadline. On Linux `notify-send`, the last resort,
returns once the notification is queued, so nothing says it was read.

What the program prints (for a run handed over from a terminal, the report too) goes to a log in a
private folder of the person's own,
`soyeht-next-uninstall/<profile>-<PID>.log` under `~/Library/Logs` (macOS),
`%LOCALAPPDATA%` (Windows) or `$XDG_STATE_HOME`, else `~/.local/state` (Linux). A message about a
run that did not finish, or left something behind, names the file. When the log stays and when it
goes is said above (**The logs of the runs that uninstall on their own**). A run whose standard
error is a terminal (someone typed `--after`) prints as any command does and shows no message.

`--remove-app` removes the app's own files last, after everything else worked:

- on a Mac, the app around the program (`<name>.app/Contents/MacOS/soyeht`) goes to the Trash. It is
  refused, before anything changes, unless the program is inside an app whose `Info.plist` names the
  profile's bundle identifier, and never for a place of the legacy app;
- on Linux, when the program runs from the folder the AppImage copied its programs to
  (`soyeht-next-appimage/programs`, ADR 0121), that folder is removed only when no other profile
  uses it (no registered unit or running program of another profile pointing into it); if it stays,
  `"appKept"` says so. The AppImage file and a package's files are the person's and the package
  manager's;
- on Windows it removes nothing: the installer's uninstaller is the one path (ADR 0123).

## 8. Two profiles on one machine

Dev and prod have different names on every system, different data directories (Dev is inside
prod's), different ports and different sockets, so their services are independent and the
renderer refuses a name that would collide (a test checks the names of both profiles on all
three systems). `soyeht --profile P service ...` touches the profile `P` only. A Dev build
installed over a prod install replaces nothing of it.

## 9. Not covered

Of the release installers only the Windows one calls the seam (section 3); the Mac app and the
Linux and Windows app do through the section 3 command. Signing and notarization of the Mac package are ADR
0120. Auto-update, a machine-wide (all users) service, and starting at boot rather than at login are out of scope.
