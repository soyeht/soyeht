# Contract 27 · Keep the computer awake for the agents

Status: v1. Decision: ADR 0193. Systems: macOS, Windows, Linux. The wire is in
`contracts/protocol.json`: the settings `power.keepAwake` and `power.batteryFloorPercent`, the
method `power.status`, the event `power.changed` and the texts of `x-clientPolicy`. The system calls
are `engine/soyeht-platform/src/power`, and the engine's part is
`engine/soyeht-engine/src/keep_awake`.

## 1. What the contract promises

A person who leaves agents working and walks away does not come back to a computer that went to
sleep. There is one switch in the window, at the top right, and no command line. While it is on:

- the computer does not go to sleep for lack of activity, and **the screen may still dim and turn
  off**: only the computer is kept awake;
- closing the lid of a laptop does not stop the agents (section 4 says how, system by system, and
  what the person is told when a system cannot promise it);
- on mains power the computer stays awake without a limit; on a battery it stays awake until the
  charge reaches the floor the person chose, and then it is let go to sleep as usual (section 3);
- when the switch goes off, when the engine stops, and when the engine crashes, the system goes back
  to what it did before.

The engine holds the lock, not the window: it is the engine that runs the agents and that lives
after the window is closed. Every client (the Mac, the Windows and Linux app, a phone) shows and
changes the same state.

## 2. The wire

| What | Name | Meaning |
| --- | --- | --- |
| Setting | `power.keepAwake` | `true` when the person asked. Default `false`. Stored by the engine, so it survives a restart. |
| Setting | `power.batteryFloorPercent` | The charge at which a battery stops being drained, one of the choices of the contract: 10, 20 (default), 30, 50, or 100, which is "never on battery". |
| Method | `power.status` | The state the engine is in (`PowerStatus`). |
| Event | `power.changed` | The same, sent when it changes. Not stored: a client reads `power.status` when it connects. |

`power.keepAwake` is changed with `settings.set` like any setting, by a human or a paired device and
never by an agent. The engine answers once the system has taken or let go of the lock, which can
take a moment, so a client shows the switch as pending until the answer comes. The choices of the
floor, and its default, are in the contract and are the only values the engine stores: a client
offers exactly `Setting.powerBatteryFloorPercentChoices` (Swift) or
`setting::POWER_BATTERY_FLOOR_PERCENT_CHOICES` (Rust) and types no number.

`PowerStatus` says:

- `keepAwake`: the setting;
- `state`: `off` (not asked), `held`, `paused` (asked, and let go for the reason in
  `pausedReason`; the engine holds again by itself), `unsupported` (this system cannot be kept
  awake; nothing is held), `failed` (the system said no; the engine tries again within a minute) or
  `needs_approval` (a Mac laptop, kept awake as in `held`, whose lid is not covered until the person
  approves the helper once, section 4; the engine looks again every minute, and the state becomes
  `held` with `lidCovered` once it is approved);
- `pausedReason`: `battery_floor` (the charge reached the floor) or `battery_only` (the floor is
  "never on battery" and the computer runs on its battery);
- `lidCovered`: `true` only while `held`, and when closing the lid is covered too;
- `batteryPercent`: the charge, when the computer runs on a battery.

What a client says comes from `x-clientPolicy.texts` (`keepAwakeTitle`, `keepAwakeHelp`,
`keepAwakeLidNote`, `keepAwakeBatteryNote`, `keepAwakePausedFloor` with `{percent}`,
`keepAwakePausedBatteryOnly`, `keepAwakeBatteryFloorTitle`, `keepAwakeBatteryFloorOnly`,
`keepAwakeUnsupported`, `keepAwakeFailed`, `keepAwakeNeedsApproval`, `keepAwakeApprove`). The
button in the window reads on while the state is `held` or `needs_approval`. A `paused` one shows the reason
("Paused: battery at 20%.", the floor the person chose), a `failed` or `unsupported` one the
matching text, and `keepAwakeLidNote` is shown while `held` and `lidCovered` is false. The popover
of the button and Preferences show the same two settings. The switch inside them shows what the
person asked for (`keepAwake`), not what the engine did, so a paused or failed request can still be
turned off, and it is pending until the engine answers. The floor picker offers exactly the choices
of the contract and names the largest one `keepAwakeBatteryFloorOnly`.

On the Mac, while the lid waits for the helper of section 4 and the switch is on, the popover
shows `keepAwakeNeedsApproval` with a button, `keepAwakeApprove`, that opens the place where it is
approved. The state is the engine's `needs_approval`, or `held` while the Mac's own reading of the
system (`PowerReplica.helperNeedsApproval`) says the helper waits, which is the faster word. The
engine knows whether the computer has a lid, so only its `needs_approval` brings the helper in: a
Mac with no lid never registers it and never shows the note. The helper is registered with the
system (`PowerHelperRegistration`, off the main actor; the system shows its own notice of a
background item) by two actions of the person's on this computer and by nothing else: turning the
switch on, once the engine took the wish, arms the registration, and the first `needs_approval`
after that (or one that came before the engine's reply) registers it, once, with no retry when
`needs_approval` comes again; and a click on the button registers it when the system does not know
it, then opens System Settings at Login Items, unless the wish went off meanwhile
(`PowerReplica.requestHelperApproval`). A wish that was already on when the app started (set from
the phone or the command line) only reads the system's state, so the note shows with the button,
and nothing registers until the person clicks. Nothing registers at launch, and a client with no
registration (the phone) never registers or opens anything.

## 3. The battery

The engine reads where the computer gets its power every minute (`soyeht_platform::power::source`:
IOPowerSources on macOS, `GetSystemPowerStatus` on Windows, `/sys/class/power_supply` on Linux),
off the Core lock, and decides with one pure rule (`keep_awake::policy::decide`):

| The computer | The lock |
| --- | --- |
| mains power, or no battery | held, with no limit |
| a battery, charge above the floor | held |
| a battery, charge at or under the floor | let go; `paused`, `battery_floor` |
| a battery, floor 100 | let go; `paused`, `battery_only` |
| a battery that does not say its charge | held (a floor cannot be kept without the charge) |

When mains power returns, or the person picks a lower floor, the next reading holds again, as long as
the switch is still on. A computer is on its battery when it has one and no mains supply is online:
the battery of a mouse or a phone does not count.

## 4. The lid

An assertion that the system must not idle-sleep does not keep a laptop running with its lid closed:
the macOS header says the system "may still sleep for lid close", and the Windows documentation says
the same of closing the lid. What each system gives, without administrator rights where it can:

| System | Idle sleep | Lid closed |
| --- | --- | --- |
| Linux | logind inhibitor `sleep:idle` | logind inhibitor `handle-lid-switch`, asked for in the same connection; an ordinary user may ask for it with the default policy. When the system says no, `lidCovered` is `false`. Released by the system when the engine ends. |
| Windows | `SetThreadExecutionState(ES_CONTINUOUS \| ES_SYSTEM_REQUIRED)` on a thread of its own, never `ES_DISPLAY_REQUIRED` | the lid action of the power plan, set to "do nothing" while the switch is on; what was there is saved and put back (ADR 0193). |
| macOS | IOKit assertion `PreventUserIdleSystemSleep` | a helper (`soyeht-powerd`, a launchd daemon in the app) that the person approves once in System Settings sets the system's sleep-disabled flag while the switch is on and puts it back (ADR 0193). Without the approval the lid is not covered: a laptop says `needs_approval`, a Mac with no battery stays `held` with `lidCovered` `false`. |

The helper checks who connects once, when the connection is made: the peer's user must be the
console user and, in a signed app, its code the engine's. A connection that was admitted keeps its
hold when another person takes the console with Fast User Switching, until the engine ends it or
stops its heartbeat (the helper lets go after 20 seconds of silence); the new person at the console
cannot connect unless it is that person's own engine, and while the first connection holds the
helper tells it `busy`. A helper that is not found on one beat is not reported at once: the state is
`needs_approval` only when it is missing on two beats in a row (the engine looks every minute, and the
heartbeat is 5 seconds), so a helper that is restarting is not mistaken for one that was never approved.

Closed-lid running on a battery drains it, and a laptop in a bag can heat up: `keepAwakeBatteryNote`
says so, and the helper and the floor are what limit it. The engine never changes a system setting it
does not put back, and it only puts back what it changed: a setting the person made themselves
before is left as it is.

## 5. Where it lives

`soyeht_platform::power` has the same public shape on every system (`keep_awake`, `source`, `Hold`,
`Error` with the kinds `unsupported`, `unavailable`, `refused` and `io`; a system with no way to
hold answers `unsupported`). The engine's `keep_awake` module holds the port to it
(`AwakePort`, replaced in a test through `Hooks::keep_awake_port`), the policy, and the watch that
runs beside the tick. No system call runs under the Core lock (ADR 0079): turning the switch on or
off stores the setting under the lock when the request arrives and answers through
`Outcome::Offload`, and the watch reads and holds off the lock and records the result under it.

The setting is the truth and the system's lock follows it. Each pass takes a number, a pass that a
newer one overtook does not touch the lock and is not recorded, and a request that is answered
late or overtaken wakes the watch, which makes a pass whatever the setting says, so a lock nothing
accounts for is let go within a minute. A request whose system call outlasts its wait is answered
with the setting it stored, before the lock is known to be held: the `power.changed` event comes
after the reply, when the watch records what the system did. A failure of the system or of the store that repeats is
logged at its first round and when its kind changes, and never ends the watch. When the engine
ends it lets go of the lock first (bounded to a few seconds) and marks itself closed, so a pass
of the detached watch cannot hold again.

## 6. What a test can show

- `power::source` on Linux reads a folder of supplies: a discharging battery with no mains online, a
  charging one, a computer with no battery, and a device battery that is not the computer's.
- The D-Bus call to logind is built and its reply read from bytes in the platform's tests, and on a
  machine with systemd-logind the test holds the lock and finds it in `systemd-inhibit --list`.
- On macOS the test holds the assertion and finds it, then not, in `pmset -g assertions`.
- The helper's words (`soyeht_platform::power::helper`), its marker and release rules, its socket,
  heartbeat and refusal of a peer are tested without root against a fake flag; the engine's client
  of it is tested against a fake helper on a socket. The flag itself, the console-user and code
  checks and the engine's end-to-end run are measured on a Mac (ADR 0193).
- The engine tests run the switch, the battery rule, the floor choices, the refusal and the restart
  against a fake port.
