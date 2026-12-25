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
| Setting | `power.keepAwakeOnlyWhileAgentsWork` | `true` when the person asked for the lock only while an agent works (section 7). Default `false`. Stored by the engine. |
| Setting | `power.batteryFloorPercent` | The charge at which a battery stops being drained, one of the choices of the contract: 10, 20 (default), 30, 50, or 100, which is "never on battery". |
| Method | `power.status` | The state the engine is in (`PowerStatus`). |
| Event | `power.changed` | The same, sent when it changes. Not stored: a client reads `power.status` when it connects. |

`power.keepAwake` and `power.keepAwakeOnlyWhileAgentsWork` are changed with `settings.set` like any
setting, by a human or a paired device and never by an agent. The engine answers once the system has taken or let go of the lock, which can
take a moment, so a client shows the switch as pending until the answer comes. The choices of the
floor, and its default, are in the contract and are the only values the engine stores: a client
offers exactly `Setting.powerBatteryFloorPercentChoices` (Swift) or
`setting::POWER_BATTERY_FLOOR_PERCENT_CHOICES` (Rust) and types no number.

`PowerStatus` says:

- `keepAwake`: the setting `power.keepAwake`;
- `state`: `off` (not asked), `held`, `paused` (asked, and let go for the reason in
  `pausedReason`; the engine holds again by itself), `unsupported` (this system cannot be kept
  awake; nothing is held), `failed` (the system said no; the engine tries again within a minute) or
  `needs_approval` (a Mac laptop, kept awake as in `held`, whose lid is not covered until the person
  approves the helper once, section 4; the engine looks again every minute, and the state becomes
  `held` with `lidCovered` once it is approved);
- `pausedReason`, only while `paused`: `battery_floor` (the charge reached the floor),
  `battery_only` (the floor is "never on battery" and the computer runs on its battery) or
  `no_agent_working` (the lock was asked for only while an agent works and none does, section 7);
- `releaseAt`, only while `held` or `needs_approval` with no agent at work (section 7): when the
  lock is let go if no agent starts meanwhile (RFC 3339);
- `lidCovered`: `true` only while `held`, and when closing the lid is covered too;
- `batteryPercent`: the charge, when the computer runs on a battery.

What a client says comes from `x-clientPolicy.texts` (`keepAwakeTitle`, `keepAwakeHelp`,
`keepAwakeLidNote`, `keepAwakeBatteryNote`, `keepAwakePausedFloor` with `{percent}`,
`keepAwakePausedBatteryOnly`, `keepAwakeBatteryFloorTitle`, `keepAwakeBatteryFloorOnly`,
`keepAwakeUnsupported`, `keepAwakeFailed`, `keepAwakeNeedsApproval`, `keepAwakeApprove`,
`keepAwakeAgentIdle`, `keepAwakeStaysUntil` with `{time}`, the last two by section 7). A `paused`
switch shows the reason ("Paused: battery at 20%.", the floor the person chose), a `failed` or
`unsupported` one the matching text, and `keepAwakeLidNote` is shown while `held` and `lidCovered`
is false. The popover of the switch and Preferences show the same two settings. In the Windows and
Linux app the switch reads on while the wish is on: in the accent colour while the state is `held`,
and in the warning colour, with the reason, while the wish is on and the lock is not held (`paused`,
`failed`, `unsupported`, or a state a build does not know). On the Mac the button in the window
reads on while the state is `held` or `needs_approval`, and the switch inside its popover shows what
the person asked for (`keepAwake`), not what the engine did, so a paused or failed request can still
be turned off, and it is pending until the engine answers. The floor picker offers exactly the
choices of the contract and names the largest one `keepAwakeBatteryFloorOnly`.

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
| any of the "held" rows, only while an agent works, and none keeps it (section 7) | let go; `paused`, `no_agent_working` |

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
`needs_approval` only when it is missing on two beats in a row (the engine looks every minute, and
the heartbeat is 5 seconds), so a helper that is restarting is not mistaken for one that was never
approved. A hold that follows one that waited for the approval says `needs_approval` at its first
miss.

Closed-lid running on a battery drains it, and a laptop in a bag can heat up: `keepAwakeBatteryNote`
says so, and the helper and the floor are what limit it. The engine never changes a system setting it
does not put back, and it only puts back what it changed: a setting the person made themselves
before is left as it is.

### Removing the helper (macOS)

`soyeht uninstall` removes the helper, after the engine and the supervisor are stopped and before the
app goes to the Trash. Stopping the engine closes its connection, so the helper has already put the
sleep setting back when the rest begins. The command then runs two programs of the app, each of which
does that one thing within a deadline and prints nothing of the environment:

1. `soyeht-engine --profile <profile> --remove-power-helper` says `remove` to the helper. The command
   line cannot say it: a signed helper answers only the engine. The helper lets go of the flag first
   (one it set and no other; unless it then reads off, the helper answers `error` and deletes
   nothing), deletes its
   marker folder `/var/db/<label>` and its log folder `/var/log/<label>`, and answers `removed`. Its
   socket folder `/var/run/<label>` goes when it ends. It deletes those three folders and nothing
   else: each only when it is root's and nobody else can write in it, with the files directly inside,
   no link followed. A `hold` after a `remove` restores the folders only while the helper is still
   registered; after the uninstall's helper step it is unregistered, like the services, and
   keep-awake returns when the person turns it on again and the app registers it. An uninstall
   refused or cancelled before the services stop never reaches this step.
2. `<the app's program> --unregister-power-helper` (`uninstallUnregisterHelperFlag`) unregisters the
   daemon with `SMAppService`, which only the app can, and launchd stops the helper. A helper that
   was never registered is nothing to do. One that waits for the person's approval is unregistered;
   it never ran, so it has no folders.

What stays is said in the uninstall's report (`leftBehind`), and none of it stops the uninstall: a
folder that is still there, with the `sudo rm -rf` command that removes it; the registration, with
where to turn it off (System Settings, General, Login Items); and, when the helper had run and did not
answer `removed`, how to see and to clear the sleep setting (`pmset -g`, `sudo pmset -a disablesleep
0`). A helper that was never registered leaves nothing and the report says nothing of it.

**An update and a quit remove nothing:** neither runs either program.

**Dragged to the Trash, the app takes none of this with it.** The helper stays registered, with its
entry in Login Items and its folders, and the engine's login agent stays, inert. The helper holds
nothing: the engine and the supervisor end when their program's file has been missing for three looks
ten seconds apart (ADR 0130), which closes the connection, and without a connection the helper holds
no flag. Putting the app back and uninstalling it removes what stayed. A `soyeht` that is not inside
the app of the profile (a build of the source) cannot run the two programs, and only reports the
folders it finds.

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

## 6. The Windows and Linux app

The window reads `power.status` when it connects and keeps what `power.changed` and
`settings.changed` say, in `soyeht_client::keep_awake`; the sentences are the `texts` of
`x-clientPolicy` and the floors are the choices of the setting. One value, `keep_awake::View`, says
what the three places show, so they never disagree:

- a button at the top right of the window, left of the system's window controls: the coffee cup in
  the accent while `held`, in the warning colour while the wish is on and the lock is not held, and in the secondary ink
  otherwise. It is out of reach until the engine has answered, and its tooltip says why in that state;
- its popover (`desktop.keepAwakePopoverWidth` wide until the Mac draws it too): the switch, `keepAwakeHelp`, the line of
  `paused`, `failed` or `unsupported`, the choices of the floor with the chosen one checked, and the
  notes of the lid and of the battery;
- the same switch and the same choices in the Setup panel of Preferences.

A switch whose wish is on but whose lock is not held (`paused`, `failed`, or `unsupported` with
the wish still on, or a state this build does not know) reads on in the warning colour, with the
line that says why, and a press turns the wish off. A wish that is off on an `unsupported` system
cannot be turned on. A press shows the new position at once as pending, and the switch cannot be
pressed again until the engine answers or the connection ends.

The window reads the state after the subscription is open. The engine sends `power.changed` only
when the state really changes, so a `power.changed` or `settings.changed` heard while the read was
in flight is newer than the read's answer, and the answer does not overwrite it.

## 7. Only while an agent works

The person has three choices, made of two settings:

| Choice | `power.keepAwake` | `power.keepAwakeOnlyWhileAgentsWork` |
| --- | --- | --- |
| Off (`keepAwakeModeOff`) | `false` | either |
| Always (`keepAwakeModeAlways`) | `true` | `false` |
| While an agent works (`keepAwakeModeWhileWorking`) | `true` | `true` |

A client that only knows the switch keeps working: turning it off and on leaves the second setting
as it was. A client with the three choices sets the second setting first and `power.keepAwake`
after it, so that choosing a mode from off never passes through the other one. Both settings are
changed by a human or a paired device, and the engine answers once the system has taken or let go of
the lock.

**When an agent is at work** (`engine/soyeht-engine/src/keep_awake/work.rs`), with no list of which
pane or harness it is, so the helpers a chief started count like any other:

- an agent pane whose turn is open and does not wait for the person, however its state reads
  (working, cancelling, silent);
- an agent pane with a queued prompt that will run (the queue is not paused), and one that is
  switching harness or whose process is being started, which installs its adapter first when it has
  to; none of these counts for a session that failed or needs a sign-in;
- an agent pane with subagents its harness reported still going, whatever the pane's own state,
  until it is dead or closed. A pane that waits for the person counts them unless every one of them
  is itself asking the person something (a file or terminal request the engine is answering is not
  a question);
- a move of a session (contract 26): the engine's own work on it (packing, cloning, placing the
  files, starting the agent, pushing), and each request that carries its data (`move.receive`,
  `move.part.get`, `move.part.put`), once the engine accepted it;
- a terminal pane that runs a harness the engine knows, from the moment it prints. A harness in a
  terminal tells the engine of no turn: it draws while it works and is still at its prompt, so its
  output is the sign. What a person types there, or a redraw after a resize, counts too. While this
  mode is on, the engine reads which program a pane that printed runs even with no app open.

A plain shell is not at work, whatever it prints.

**A question for the person** (a permission or a form, `waiting_for_you`) is not work, and still
keeps the computer awake for `powerAgentWaitingHoldSec` after it was asked, so that it can be
answered from a phone; a sleeping computer cannot be reached. Then it is let go. Each question has
its own hold, so an agent that asks again within the hold keeps the computer awake down to the
battery floor. A pane waiting with no open question holds nothing beyond the grace. The battery floor
applies first.

**The grace.** The lock is wanted until `powerAgentGraceSec` after the last sign of work, so the
computer does not go to sleep between two turns. There is no timer of its own: the engine looks
when a pane changes, and the end of the grace and of a hold are deadlines of its tick.

**What the clients are told.** Every client says the same (the Windows and Linux app does not yet).
While the lock is kept the state is `held` (or `needs_approval`). With
`power.keepAwakeOnlyWhileAgentsWork` on and no agent at work (the grace, or a question) it carries
`releaseAt`, the time the lock is let go if nothing starts, and a client says `keepAwakeStaysUntil`
with that time as the person's own clock writes it, quietly, not as a warning; a state with no
`releaseAt` adds nothing, and neither does a `releaseAt` that is not a time or comes with another
state. When the lock is let go, the state is `paused` with `pausedReason` `no_agent_working`, and a
client says `keepAwakeAgentIdle`, quietly too. The cases of
`contracts/vectors/keep-awake-presentation.json` hold what a client shows of each state. The grace
of a terminal harness reads as work, because nothing tells its end from a pause in its drawing, and
so does the grace after a part of a move is carried, so that a move is told once however many parts
it has. The battery rule of section 3 applies first: at the floor the reason is the battery's,
whether an agent works or not. At the floor, and on a system that cannot be held, the engine also
stops reading which programs the terminals run for this mode.

**What this does not see:**

- a harness run headless in a terminal pane that prints nothing for longer than the grace;
- commands an agent left running in the background after its turn ended;
- a tool call that runs beside one that asks (parallel tool calls): the pane waits for the person,
  so once the hold ends the computer may sleep while the other call still runs;
- a subagent its harness never reports as finished keeps the computer awake down to the battery
  floor, as does a harness in a terminal that repaints while idle;
- an agent turn that hangs keeps the computer awake until it is cancelled or the battery floor.

**The lid note** (`keepAwakeLidNote`) speaks of the computer Soyeht's engine runs on, which is not
always the device the person holds.

## 8. What a test can show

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
