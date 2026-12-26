# ADR 0193: The engine keeps the computer awake for the agents

- Status: accepted (the engine, the Linux lock, the assertions of macOS and Windows, the lid of
  Windows and the macOS helper)
- Date: 2026-12-17

## Context

People leave agents running and the computer goes to sleep, or the laptop is closed and everything
stops. Several tools for Mac, Windows and Linux solve it with a switch; the owner wants one in the
window, with no command line, that works on the three systems, with the lid closed too, and that
does not drain a battery to nothing.

## Decision

**The engine holds the lock, and the state is the engine's.** It runs the agents and lives past the
window. The wish is the setting `power.keepAwake`, the battery floor is the setting
`power.batteryFloorPercent` (its choices, 10, 20, 30, 50 and 100 for "never on battery", and its
default are in `x-settings`, so no client types them), and the state is `power.status` and the
event `power.changed`. Contract 27 is the whole description. No new method changes the wish:
`settings.set` does, and the engine answers it after the system took or let go of the lock, off the
Core lock (ADR 0079).

**Only while an agent works is a second setting, not a third value of the first.**
`power.keepAwake` stays the person's on or off, so every client that knows the switch keeps working,
and `power.keepAwakeOnlyWhileAgentsWork` narrows it (contract 27, section 7). An idle engine says
so with a pause reason of its own, `no_agent_working`, rather than a new state, since `paused`
already means asked, let go, and held again by itself. A harness in a terminal pane reports no
turn: its hooks cover only some harnesses and say nothing when a turn is interrupted, so what it
prints is its sign of work, with a grace after it (`powerAgentGraceSec`). A question for the
person keeps the computer awake for a bounded time (`powerAgentWaitingHoldSec`), since a sleeping
computer cannot be answered from a phone. While the lock is kept with nobody at work the status is
`held` with `releaseAt`, the time it is let go: a field of its own, so that `pausedReason` says only
why a lock is not held, and no state is added for it.

**One seam, `soyeht_platform::power`,** with the same shape on every system:

- macOS: `IOPMAssertionCreateWithName` with `PreventUserIdleSystemSleep`. The display is not
  asserted. The assertion ends with the process.
- Windows: `SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED)` on a thread of its own,
  because the state belongs to the thread that set it.
- Linux: logind inhibitors over the system bus: `sleep:idle` and `handle-lid-switch`, both `block`.
  The bus is spoken to directly (a Unix socket, `EXTERNAL` authentication, one method call that
  returns a descriptor): the engine's lockfile has no D-Bus crate, and one would add dozens for a
  single call. The code is `power/linux/wire.rs`, pure and tested from bytes, and `power/linux/mod.rs`.
  The locks are descriptors, so the system releases them when the process ends however it ends.

**The battery rule is one pure function** (`keep_awake::policy::decide`): mains power holds without
a limit; on a battery the lock is let go at the floor or under it, and held again when mains power
returns. The power source is read every minute by a watch beside the tick, off the Core lock, and is
read in the same pass that holds, so the two never disagree.

**The lid is covered, and where it cannot be, the person is told.** Sources: the header of IOKit
(`IOPMLib.h`) says the idle-sleep assertion does not stop sleep "for lid close", and the Windows
documentation of `SetThreadExecutionState` says the same of the lid; so an assertion alone is not
enough on those two.

- *Linux* needs nothing more: logind's `handle-lid-switch` inhibitor is the documented way
  (`logind.conf(5)`, `systemd-inhibit(1)`), an ordinary user may ask for it, and it ends with the
  process.
- *Mac* (slice "mac helper"): what works without a physical display, as used by Amphetamine's
  closed-display mode, whose support pages say it needs a helper and that sleep prevention can
  persist after a crash
  (iffy.freshdesk.com, "Amphetamine closed display mode", "About failed closed display mode
  sessions", "Amphetamine enhancer install failure"), and by tools such as Sleepless and lidawake,
  is the system's sleep-disabled flag, the one `pmset disablesleep 1` sets and that needs root.
  Soyeht does it with a small helper (`soyeht-powerd`), a launchd daemon inside the app bundle that the
  app registers with `SMAppService` and the person approves once in System Settings; the app never
  asks for or types a password. The helper's rules are in "The helper" below.
- *Windows*: the lid action of the active power plan is a setting of the
  current user's plan; while the switch is on it is set to "do nothing" and what it was is written
  to a file in the engine's data directory, to be put back when the switch goes off, when the engine
  ends, and at the next engine start when the file is still there (the engine crashed). Only the two
  values the engine changed are written back, and only when they are still what the engine set: a
  plan the person edited meanwhile is left alone. The record is written, and made durable, before
  the plan is changed. Setting the action needs no elevation: the plan in use is the user's own
  (`PowerWriteACValueIndex` and `PowerWriteDCValueIndex` through `powrprof`, then
  `PowerSetActiveScheme`), which was checked on Windows 11 from a process that was not elevated. A plan that
  is not the one in use when the record is read is written back too, without being made active.
  The record stays until every side it names is written back or holds a value the person chose,
  and nothing is covered over a record that is still there. Task Scheduler ends the engine's
  process, which runs no destructor, so the service seam puts the settings back itself once the
  engine is gone, when it stops the engine and when it removes the task (`Commands::put_power_back`,
  which calls `power::recover`), and a graceful engine end lets go of the lock before it exits.
  A plan that was deleted meanwhile has nothing to put back and settles the record. The service
  takes the engine's singleton lock while it puts the settings back, so that a window that starts
  the engine again waits for it.
  Two things are not covered: a plan the person switches to during the hold keeps its own lid
  action, and a person who sets "do nothing" on a covered side during the hold gets the old value
  back at the end, since the plan cannot say who wrote it.

**The battery protects the lid.** Running closed on a battery drains it and a bag can heat up. The
floor applies to it as to everything else, the UI says so (`keepAwakeBatteryNote`), and the Mac
helper has its own last-resort floor, in case the engine hangs.

### The helper (macOS)

`soyeht-powerd` is a Layer 2 crate beside `soyeht-platform`; it depends on no Soyeht crate except,
if needed, `soyeht-platform`, and it is in `scripts/check_layers.py` and in the list of `AGENTS.md`.

*What it can do.* One thing: set and clear the sleep-disabled flag. It runs no command, reads no
path a client names and has no other request.

*Who may ask.* It listens on a Unix socket in a folder only root can write. A connection is accepted
only when its peer's uid is the console user's (mandatory), and, once the app is signed, when the
peer's code signature is the engine's (mandatory, checked through the peer's audit token with the
Security framework); an unsigned development build skips only the second check and says so in the
log. A refused peer gets no answer and no log line carries a name or a path.

*Who clears it.* The flag is held only while a connection from the engine is open and the engine
sends a heartbeat. The helper clears it when the engine asks, when the connection closes (the
engine stopped or crashed), when a heartbeat is missed, when the battery reaches its own floor, when
the machine reports a thermal state at serious or worse, and when the helper starts or ends.
It keeps a marker file naming that it set the flag, written before it sets it: it clears the flag
at start only when the marker says it was the one that set it, and it never clears a flag that was
already on when it was asked, which is the person's own `pmset` setting.

*The socket and the words.* The helper's label is the profile's `powerdLaunchdLabel`
(`<prefix>.powerd`, so it contains "next"), its socket is `/var/run/<label>/power.sock` in a folder
of root's (mode 0755; the socket is 0666, because who may use it is decided by the peer and not by
the mode) and its marker is `/var/db/<label>/set-by-powerd` (0700, outliving a reboot as the flag
does). The words are two requests, `hold <floor>` and `release`, and the answers `held`,
`lifted battery`, `lifted thermal`, `released`, `busy` and `error`, in lines of at most 32 bytes
(`soyeht_platform::power::helper`, which the helper and the engine both use). `hold` is said again every
5 seconds: it is the heartbeat, it carries the floor, and the answer tells the engine whether the
flag is on. The helper lets go after 20 seconds of silence. One connection holds at a time; another
is told `busy` and closed. The helper looks at the battery and the heat every 10 seconds as well, so
a hung engine does not keep a draining laptop awake, and it has a floor of its own (5%) under the
engine's.

*The flag.* It is the `SleepDisabled` key of the system power settings, read with
`IOPMCopySystemPowerSettings` and set with `IOPMSetSystemPowerSetting`, which the system allows only
to root; it is what `pmset disablesleep` writes. The helper sets it only while the flag is off and
the marker is written (written and flushed first, so a crash between the two still leaves it), and
clears it only when the marker exists. Heat is read from the system's thermal-pressure level
(`com.apple.system.thermalpressurelevel`), and "serious" is level 2 or more, the level
`NSProcessInfo` calls serious; a system that does not say is taken as not hot.

*In the app.* `Contents/Library/LaunchDaemons/<label>.plist` is written into the bundle by
`apps/mac/powerd-plist.sh`, a build phase of the project (the label comes from the build setting
`SOYEHT_POWERD_LABEL`, which `scripts/package_mac.py` sets from the profile), and names the helper
program in `Contents/MacOS` with `--label` and `--engine-identifier`. `scripts/package_mac.py`
builds, signs (under the profile's identifier) and checks both. The app registers it with
`SMAppService.daemon(plistName:)` (`PowerHelperRegistration` in `apps/shared`) when the person turns
keep-awake on, never at launch, and opens System Settings at Login Items only when the person
clicks (`SMAppService.openSystemSettingsLoginItems()`). The person approves once; neither the app
nor the helper ever asks for a password.

*In the engine.* `soyeht_platform::power::Hold::cover_lid` opens one connection to the helper and
keeps it for as long as the hold lives; dropping the hold, or the process ending, closes it, which
clears the flag. A helper that is not there is not an error of the hold: the idle assertion
stands, `lidCovered` is false, and on a computer with an internal battery the state is
`needs_approval`, the new, additive value of `PowerState` that makes clients show
`keepAwakeNeedsApproval`.

*Threat model.* What must not happen: a local program that is not the engine keeps the machine
awake or clears a setting; a program makes the helper clear a flag the person set; a crash leaves
the flag on for good.

- A program of another user, and root's own, is not served: the peer's user is read from the
  credentials the kernel took at `connect` (`LOCAL_PEERCRED`) and must be the console user, and
  never root. Nothing the peer says counts. A refused peer gets no answer and no log line carries
  a name or a path.
- A program of the console user that is not the engine is not served once the helper is signed: the
  peer's audit token (`LOCAL_PEERTOKEN`, which cannot be reused by another process the way a process id
  can) is checked with the Security framework against `anchor apple generic and identifier
  "<engine identifier>" and certificate leaf[subject.OU] = "<the helper's own team>"`. The
  team is read from the helper's own signature, so no team is written in the repository, and the
  helper and the engine, signed by one identity in one app, always agree. An unsigned
  development build (the helper has no team) skips only this second check and logs
  `powerd.unsigned_build`. A requirement is never built from text that is not plain letters,
  digits, dots and dashes.
- Not covered, on purpose: a program running as the console user with the engine's own signature
  (it is the engine) and a program that can write to `/var/run` or `/var/db` (it is root). A program
  that already runs as the person can run `pmset` only with a password, which is what the helper
  stops it from avoiding.
- Admission is checked once, when a connection is made. A person who switches users with Fast User
  Switching while the engine holds keeps that hold until the engine's connection ends (the engine
  of the first user is still running, and the heartbeat or the close is what lets go); the second
  user at the console cannot connect unless it is that user's own engine, and the helper serves one
  holder at a time, so it is told `busy` while the first holds.
- The dev and prod apps have helpers of their own (their labels, sockets and markers differ) and an
  engine speaks only to its own profile's helper. When both hold, the one that set the flag clears it
  when it lets go, and the other's hold has a gap of up to one heartbeat (5 seconds) until it sets
  the flag again; nothing hands a hold from one helper to the other.
- A flood of connections is not a way to fill the disk or the process table: the user is checked
  before a thread is spent, at most 8 connections are served at once (the others are closed
  unanswered), a refused peer and a failed accept are logged once and then as a count each minute,
  and the log is a rotating file (`soyeht_platform::log::to_file`, 5 files of 16 MiB at most) in a
  folder of root's, not a file that grows.
- A helper that is ending answers `error` to any `hold` that is still on its way, so the flag is
  never set again just before the process exits.
- Every message is a bounded line parsed exactly; anything else closes the connection and lets go.
  The helper runs no command, reads no path a client names, and its folders are made from a label
  that must be plain text containing "next".
- The flag is never left on by a crash of the engine (the connection closes, or the heartbeat
  stops), by a crash of the helper (the marker is found at the next start; launchd keeps the
  helper alive), or by removing the app (unregistering stops the daemon with a signal, which clears
  the flag). A flag the helper did not set, because the person set it, is left on in every case.
- A residue: if the person turns the flag on by hand while the helper holds it, the helper's marker
  is still there and the helper clears it when it lets go. Setting it back is one command, and the
  alternative (reading who wrote the flag) does not exist.

The helper is security-sensitive code and its slice is reviewed as such.

## Changed since

Uninstalling removes the helper (contract 27, section 4, "Removing the helper"). The protocol has a
third request, `remove`, answered `removed` or `error`, accepted from the same callers as the other
two and from no one else; "no other request" and "two requests" above no longer hold. The marker, the
socket and the log are root's, so only the helper can delete them without a password, and
unregistering stops the daemon but deletes nothing it wrote. The command line is not one of the
callers, so it has the engine say it (`soyeht-engine --remove-power-helper`), and it has the app
unregister the daemon. The cost: any program of the console user can run that mode of the engine. It
could already turn keep-awake off through the engine; what is new is that the helper's marker and log
folders are deleted. A helper that deletes when its own program lies in a Trash folder, for the app
that is dragged there, was considered and refused: a root program that deletes because of where a file
lies is a larger risk than what it would clean.

## Slices

1. This ADR, contract 27, the settings, the status and the event, the platform seam, the engine and
   the Linux inhibitors: the lid is covered on Linux.
2. The Windows lid action (`power/lid.rs`, the pure save and restore rule, and `power/windows/plan.rs`).
3. `soyeht-powerd` and the Mac's registration: the helper, its plist in the app, the registration
   logic in `apps/shared`, and the engine's client with the state `needs_approval`
   (`power/helper_client.rs`).
4. The switch and its popover on the Mac, in `apps/shared` and `apps/mac`.
5. The switch and its popover in the Windows and Linux app (contract 27, section 6).

## Consequences

- The engine holds a lock the system lists under Soyeht's own reason string, which a person can see
  in `pmset -g assertions`, `systemd-inhibit --list` or `powercfg /requests`.
- A system with no way to hold answers `unsupported` and the switch says so.
- The D-Bus reader is ours to maintain; it reads only the message kinds of one reply and ignores
  the rest, and its tests run from bytes.
