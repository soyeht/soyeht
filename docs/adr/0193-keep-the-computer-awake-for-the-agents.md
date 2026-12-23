# ADR 0193: The engine keeps the computer awake for the agents

- Status: accepted (the engine, the Linux lock, the assertions of macOS and Windows and the lid of
  Windows; the lid of macOS lands in the slice named in "Slices")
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

*Threat model.* A local program of the same user that is not the engine must not be able to keep
the machine awake or to clear a setting; the uid and signature checks are what stand in the way.
A program that can write the folder of the socket is root. The helper takes no input beyond a few
fixed messages, parsed with bounds, and a malformed one closes the connection. Removing the app
unregisters the daemon, which clears the flag as it ends. The helper is security-sensitive code and
its slice is reviewed as such.

## Slices

1. This ADR, contract 27, the settings, the status and the event, the platform seam, the engine and
   the Linux inhibitors: the lid is covered on Linux.
2. The Windows lid action (`power/lid.rs`, the pure save and restore rule, and `power/windows/plan.rs`).
3. `soyeht-powerd` and the Mac's registration.
4. The switch and its popover on the Mac, in `apps/shared` and `apps/mac`.
5. The switch and its popover in the Windows and Linux app (contract 27, section 6).

## Consequences

- The engine holds a lock the system lists under Soyeht's own reason string, which a person can see
  in `pmset -g assertions`, `systemd-inhibit --list` or `powercfg /requests`.
- A system with no way to hold answers `unsupported` and the switch says so.
- The D-Bus reader is ours to maintain; it reads only the message kinds of one reply and ignores
  the rest, and its tests run from bytes.
