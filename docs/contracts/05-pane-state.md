# Contract 05 · Pane state

Status: PARTIAL, decided by Caio on 2026-09-10. The agent pane (ACP) is
settled. The raw terminal pane awaits a data-driven EXPERIMENT;
this contract defines what the engine must prepare for that experiment.
One part of it no longer waits (2026-12-22): a harness that reports its own
state to the terminal is believed as a hint, by the rules of section 3.1,
which are built: the engine reads the reports and shows the state.
Source: (internal analysis, outside the repository) (internal analysis).

## 1. States clients receive (both pane types)
`working`, `idle`, “waiting for you” (permission or question), “no
signal”, `dead`, and **“unknown”** (only in the raw terminal pane when
confidence is low; no other app has this, and it prevents guessing).
The card phrase (contract 03 §6) is calculated from this.

## 2. Agent pane (ACP) — SETTLED
Comes from the protocol (contract 04 §8): accepted prompt → `working`;
open `session/request_permission` → “waiting for you”; `idle` → `idle`;
no notification for 90 s with an open turn → “no signal”; process exited →
`dead`. Exact; no screen reading.

## 3. Raw terminal pane — DECISION DEFERRED TO AN EXPERIMENT
This section is about telling the state from the outside, by a hook, a marker or the screen. A state
the harness reports by itself needs none of it: section 3.1.

Caio's decision: do not choose between a hook, marker or regex now. Decide
using data, like a data scientist, after measuring several harnesses.
His hypothesis: a lightweight classifier over the screen should work better
than handwritten rules (“like email: rules did not work, a classifier did”).
Simple starting signal: changing screen = working; static screen = stopped.

Rules already in effect, drawn from others' mistakes (issues):
- never declare `idle` before the first sign of life; `task_next` and the
  loop send prompts only after the first real `idle`;
- “waiting for you” only with a real request, or, in a terminal pane, with the harness's own live
  `blocked` report (section 3.1), where no request exists to answer; any new signal clears it;
- partial coverage appears as “unknown”, never as `idle`;
- if hooks are introduced, they follow the harness contract (JSON stdout,
  short duration) and are not written into the user's shared configuration.

### 3.1 The state a harness reports (decided 2026-12-22, built)

**Built:** the engine reads the reports, ties them to the harness in front and shows the state, on every system;
it has run on Linux only, and with a stand-in for the harness. The answer Claude Code waits for before it reports is
ADR 0211, which says where that stands. The needs-you list of the Mac, and of the Windows and Linux app, lists the
pane by this state (contract 24, section 1.1). **Not built:** what a message does with the state (contract 29).

Some harness programs write their own state into the terminal's output, as an operating-system
command numbered 7501: `ESC ] 7501 ; key=value:key=value... ` ended by BEL or `ESC \`. It needs no hook,
no setting and no file. This is how a terminal pane has a state whoever started the harness in it,
and the only way for one the person started by hand.

**Measured** on Linux with the real programs in a real Soyeht pane (Claude Code 2.1.354, Codex 0.179.0,
OpenCode 2.2.5): 233 sequences in 12 runs, all of them read whole by the engine, usually within 0.2 s of
what they tell. Codex and OpenCode report always. Claude Code reports only when the terminal answers its
question first; ADR 0211 says who answers, when, and what happens when nobody does. Codex ran with
`--no-daemon` there. Plain `codex`, whose panes share a background server, was run later in up to three panes at
once, and each pane got only its own reports: 368 of 368, in 23 runs. Antigravity 1.6.4 asks as Claude Code does,
and once answered it reports each state, with `kind=auth` while it signs in; it was run signed in, by hand, in a
Soyeht pane on macOS. **Not measured:** the other three on macOS; any harness on Windows; Cursor Agent.

**A report is a hint, never permission.** Any program in the pane, a file shown with `cat` or a remote
machine can print one. It may change what the pane shows, and it may hold a message back. It never
authorises typing, approving, answering or running anything. For a message it can at most make the engine
look at the screen and the foreground (contract 29, section 6).

**Reading.** The engine finds the sequences in the output it reads from the supervisor, off the Core lock, and the
bytes go on to the clients unchanged. A sequence may be cut at any byte between two reads, the two characters of
`ESC \` included, ends either way, is cancelled by CAN, SUB or an `ESC` that starts another sequence, and is
dropped when it is too long. Only the two-character forms that begin with `ESC` are read, not the single-byte (C1)
forms of the same controls. **The limits** (the longest sequence, the reports kept for a pane, the lengths of an
`id` and a name) belong to `x-limits` of `contracts/protocol.json`, which gets them with the code; this text does
not repeat the numbers. Of a report the engine keeps the state, its `kind`, its `app` and its `id`. **`msg` and
`title` are dropped where they are read**: they carry command lines and words of the conversation, so they are not
shown, stored, sent or logged.

**Whose report it is.** The table that knows the harnesses holds the `app` name each one reports (`claude-code`,
`codex`, `opencode`, `antigravity`). A report counts only when that harness is the foreground program of the terminal. The engine
then ties the report to that process, by its pid. A report whose `app` names another program than the one that
read shows is dropped, and so is a root report with none; one with an `id` and no `app` takes that of the nearest
part above it (`a/b`, then `a`, then the root), as the protocol says. (`clear` carries no `app` and applies to
what is held.)

A report can come before the engine knows the harness: one is written at its very start, and the foreground is
read only now and then. So a report that does not fit the program known to be in front is **kept aside**, the
newest of each `id`, and makes a read of the foreground due (below, "When it is read"). After that read it is
applied or dropped. Nothing is shown and nothing is typed on the strength of a report kept aside. It counts among
the records below, under the same limit.

**Records.** A report with no `id` is the program's own (the root). One with an `id` is about a part of it: a
session, a screen of its start. A new report replaces the one of the same `id`, `clear` removes it and those below
it, and a `clear` with no `id` removes all. At the limit of a pane the least recently changed goes.

| The live reports of the process in front | `state` | `confidence` |
|---|---|---|
| any `blocked`, whatever its `id`, with `kind` `permission`, `question` or `auth` | `waiting_for_you` | 0.9 |
| any `blocked` with no `kind`, or with one not known | `waiting_for_you` | 0.7 |
| else the root says `working` | `working` | 0.9 |
| else the root says `idle` or `done` | `idle` | 0.9 |
| else the root says `error` | `idle`, with a phrase that says it stopped with an error | 0.7 |
| none: nothing reported yet, `clear`, or the harness left the foreground | `unknown` | 0 |
| a report with no known harness in front (`ssh`, `tmux`, a container, a script) | `unknown` | 0 |

`source` is `osc`. The two confidences are chosen, not measured rates: they only say "below 1" and "less
sure".

- **A `blocked` of any `id` counts**, because Codex reports the review screen of its hooks under an `id` of
  its own, `startup/hooks` (seen). What its root said at that moment is not in the notes.
- **`error` was never seen.** The protocol defines it as "failed and stopped". An agent pane whose turn ends
  in an error is `idle` too (section 2), so a terminal pane says the same. It never counts as "waits at
  its prompt" for a message.
- **With no known harness in front nothing is shown**, not even a hint: nothing would end it. The
  foreground stays `ssh` when the program at the other end dies, so its last word would stay for ever.
- **A harness started through a plain shell script is never recognised**, not even while it runs. The script leads
  the terminal's foreground group, so the read sees `bash` and not the harness (Linux only, a `bash` script named
  `claude`, 6 of 6). Its reports are dropped, the question of ADR 0211 gets no answer, and the pane shows no harness
  and no state. A script that ends in `exec claude` has no such trouble: it becomes the harness (6 of 6). Nor has one
  with `set -m`, which gives the harness a group of its own (6 of 6).
- **A question a hook told** (contract 28, section 7) also makes the pane `waiting_for_you`, with `source`
  `hook`, and wins over the reports while it is held.
- No request exists behind a `blocked` report, so there is nothing to answer: no card, no button. The pane
  is opened and the person answers in the terminal.

**What ends a report.** The foreground program, not a clock. A program killed with `kill -9` sends nothing
(seen), Claude Code suspended with Ctrl+Z sends nothing (seen), OpenCode sends nothing when it exits
(seen). So:

- every live report of a process is dropped as soon as a read of the foreground shows anything other than
  that process: the shell, another program, or another run of the same harness. What was reported since the last
  read may be of either run, so it is given to the new one, except a part (an `id`) told before the first root since that read:
  a run tells its root first, and would never clear a part of the run before;
- a pane with a live report is read again whenever it prints, **whether or not an app watches** (below,
  "When it is read"). A shell that gets its terminal back prints (seen 12 to 37 ms after a kill);
- a harness brought back with `fg` is `unknown` until it reports again;
- there is no time limit: a turn may take hours, and a harness may wait for days.

A person's own `node` wrapper that stays alive after the harness is dead is still read as the harness, with the same
pid (6 of 6), and keeps the last state until it ends. The real launchers of npm end with the harness (Linux only: 159
of 159 kills, within 50 ms and once in 249 ms, and 102 of 102 normal exits), so no rule is made for this.

**What the clients get.** The state, `source`, `confidence` and the engine's own phrase, in the snapshot and
`pane.updated` like any other pane. The phrase is the engine's words for the state and the kind, never the
report's. A first change is told at once and later ones at most once a second for a pane, the newest
winning, so a loop that prints thousands of reports costs one event a second. A report raises no system
notification.

**After an engine restart** nothing is known: reports are kept in memory only. A report printed while the engine was
away is **not** applied when the engine catches up on the output, since its age is not known and the program that
printed it may be gone. The pane is `unknown` until the harness reports again. **The cost:** a harness started by
hand that already stands at a permission dialog says nothing new until it is answered, so its pane is `unknown` and
**not in the needs-you list** until then, and a message for it is held.

## 4. What the engine must prepare for the experiment (included in v1)
1. **Pane frame recording**: on each screen change, store
   `{pane, harness, harness version, t, OSC title, last N lines,
   cursor position, foreground process, bytes per second}`.
   Format: rotated JSONL per pane; enabled per pane (“record for experiment”).
2. **Ground-truth label**: for harnesses with official hooks (Claude Code,
   Codex), record timestamped hook events in the same stream as labels
   (“started”, “called tool”, “requested permission”, “stopped”).
   For ACP panes, the protocol itself provides the label.
3. **Export dataset**: an engine command combines frames + labels from a
   period into a file for analysis outside the engine (Python).
4. **Detector interface**: the engine calls a per-pane function
   `state(frame) -> (state, confidence)`; its implementation may be regex
   (baseline: reference screen rules and those in the current Swift app), the
   “changing screen” signal, or a classifier; replaceable without changing the rest.
5. **Metrics**: precision and recall by state and harness, emphasizing
   “waiting for you”; detection latency; “unknown” rate.

## 5. Experiment plan (later, with Caio)
Record hours from several harnesses; compare reference screen rules, current
app rules, the “changing screen” signal and a lightweight classifier against
the labels; decide per harness. Learn from issues: “notification with two meanings”,
“sticky state”, “background shell”, “permission prompt that looks idle”.

## Review applied (2026-09-10, finding R12)
One enum for both pane types: `starting`, `working`, `idle`, `waiting_for_you`, `cancelling`, `no_signal`, `recovering` (the pane's process was lost or stopped and the engine is starting it again; this lasts as long as the supervisor is away or the start is being tried again, and while the agent itself is recovering `pane.harness.switch` answers `pane_busy`), `dead`, `unknown`. Each state carries `source` (`protocol | hook | osc | screen | none`) and `confidence` (0–1). A pane comes to `waiting_for_you` in one of two ways: by an open request, or, in a terminal pane, by its harness, which says so itself with a `blocked` report or through a hook (section 3.1), with no request behind it; `no_signal` neither clears a request nor releases the loop/`task_next`; `starting` never becomes `idle` without a real signal; for an agent pane that signal is the open session (`pane.session_started`).

## Exit status of a dead terminal
A terminal pane in the `dead` state carries `exitCode` when the supervisor recorded the process's
exit status (a pane adopted without one has none). Clients decide from it how the exit reads: a
status of 0 only informs ("Terminal process finished."), so a one-shot command such as an agent
sign-in ends clean; a positive status warns ("Terminal process exited with status N."); a process
that ended without a status (a negative value) warns too. Windows gives a crash a number with the
high bit set; `exitCode` carries it unsigned. A dead pane with no `pid` and no `exitCode` has no
process, as when none could be started: clients show its `phrase` as a warning. `terminalNotices` of
`contracts/vectors/pane-state-presentation.json` fixes the cases that the Mac and desktop clients pass.

## The harness a terminal pane runs (ADR 0165)

A terminal pane has a harness when the foreground program of its terminal is one the engine knows: Claude Code,
Codex, OpenCode, Cursor Agent, Antigravity or Gemini CLI (not any other program, and not a harness in WSL, `tmux`, `ssh` or a container, whose
processes are not the pane's). The pane then carries `terminalHarness` with `id` (the registry id the apps know it by),
`name` and, when its install says one, `version` ("The version" below). It is absent while the foreground is a shell or anything else,
and `pane.updated` carries every change of it.

**Starting one.** A person starts a terminal that runs a harness with `pane.create {mode: "terminal", harness}`,
which gives it its hooks (contract 28, section 3); without `harness` the pane is a plain shell, which is the default
everywhere. The apps offer the harnesses of `contracts/vectors/new-pane-terminal.json`: exactly the ones `harness.list`
marks with `startsInTerminal`. A chosen one that stops being offered creates nothing. `soyeht pane create --shell
--harness ID` passes the id as it is, and the engine refuses one it does not know, has no terminal hooks for or finds
no program of.

**What the supervisor reports.** `Foreground` (the `foreground` feature of the supervisor's welcome; an engine sends it only to a supervisor that lists it, and a supervisor that does not leaves every terminal without a harness) lists, for terminals the engine names, the programs
in their foreground, each with its pid, executable path and `argv`. On macOS and Linux it is the leader of the terminal's
foreground process group (`tcgetpgrp`); on Windows, which has no foreground group in a pseudo console, it is the
processes of the pane's job in tree order (a parent before its children, a parent id counting only when that process is
no younger than its child, since ids are reused), and the engine takes the shallowest known harness reached from the
shell only through shells and launchers, never one of a harness's own children.

**How the engine tells a harness.** By a table of data (`terminal_foreground/harnesses.rs`) over the executable
path, `argv[0]` and the script argument of a host program such as `node`. A program is a harness when, and only
when: (1) a file it runs (the executable, or the script of a host program) sits in an install layout of that
harness (`.local/share/claude/versions/`, `.local/share/cursor-agent/versions/`, `Caskroom/codex/`,
`Cellar/opencode-v2/`, `node_modules/@openai/codex/`, `node_modules/@opencode/cli/`, `node_modules/opencode-ai/`,
and so on, as they were measured); or (2) `argv[0]` is the bare command name, so the shell found it on the
person's `PATH`; or (3) a file named like the command (the executable, `argv[0]`, or the script of a host program) sits in a folder of the
person's `PATH`: a harness installed with npm can run as `node` and the link npm made in a `PATH` folder, as it
was invoked (measured on macOS and Linux; of the releases measured on 2026-12-22 only Codex still does, on a Node
without `process.execve`). A binary or script merely named like a harness in a project folder is none of these and
is not matched. The rule is a heuristic, and a wrong match only mislabels an entry of `agent.list`: it grants
nothing, and slice 3's check of the terminal's screen decides whether anything may be typed. For the same reason a
run that is not the interactive program (`-p`, `exec`, `--help`) is listed as the harness while it runs; the
screen check decides whether it can receive. Sign-in terminals of an agent pane are never read or listed. The
matcher is tested on the shapes as they were measured, and on look-alikes.

**How the npm installs look.** Measured on Linux only, 659 starts of Claude Code 2.1.354, Codex 0.179.0 and OpenCode
2.2.5, each row with one result and no exception:

| Started as | What leads the terminal | Known as a harness |
|---|---|---|
| any of the three, installed globally | the maker's native program; for Codex on Node 20.19.1, `node` and the link | yes; OpenCode only by its name, until its package became a layout |
| Claude Code, installed in a project | its native program | yes |
| Codex, installed in a project | the native program of its platform package; on Node 20.19.1 `node` and a relative link | **no**, until the platform packages became layouts; behind the relative link still **no** |
| OpenCode, installed in a project | its native program | **no**, until its package became a layout |
| any of the three, under `npx` | `node`, titled `npm exec` and the name | **no** |

**Where the answer is no, the person sees a terminal pane with no status, and nothing that says something is wrong.**
The pane is no recipient of messages and is not in the needs-you list. Its reports are dropped, and Claude Code under
`npx` gets no answer (ADR 0211) and never reports, 75 of 75.

Since those starts the table has gained `node_modules/@opencode/cli/` (OpenCode 2 is that package; `opencode-ai` has no
2.x, its latest is 1.19.6, and it stays for who still has it). So OpenCode is known in a project too, tested on the path
that was read and not by a new start. The install hint of the contract names the package the table lists first, and a
test holds the two together. The table has gained the platform packages of Codex too
(`node_modules/@openai/codex-linux-x64/`, seen running, and those of the other systems, whose names are read in the
manifest of its own package). With them Codex is known in a project, except behind a relative link; tested on the
paths that were recorded and not by a new start. `npx` stays unknown.
**Not measured:** macOS and Windows, pnpm, yarn, bun, and `npx` when it has to download.

**What is reported.** A program is reported with its executable path (at most 1000 bytes), at most 8 arguments of at
most 400 bytes (`argv[0]` and the script argument are what the matcher needs), and at most 64 programs of a job; a job
read on Windows is read for at most 256 process ids. The whole answer is held to an eighth of the largest JSON frame:
a terminal whose programs do not all fit is marked `truncated`, and terminals past the budget are left out of the
answer. The engine keeps what it knew of a pane that is left out, and of one that is `truncated` and shows no harness
(none shown does not say none runs); a `truncated` answer that does show a harness is applied.

**The version.** Read from the install path, from the part (or the one after it) that follows the harness's own
install layout (`2.1.325`, `0.169.0`, `2026.09.02-c22c1a3`): three numbers joined by dots, with an optional
suffix. A version elsewhere in the path (a node manager's folder) is not read, nor one in a path the supervisor
cut short. No program is ever run to ask.

An install through npm carries no version in its path. There it is read from the `package.json` **in the folder where
the harness's install layout ends**: its `version`, and nothing else of the file. It is not the nearest
`package.json`: for Codex that one belongs to the platform package and says `0.179.0-linux-x64`. When the layout that
matched is the platform package itself, that ending is cut. With `node` in front the script is a link that holds no
layout, so the link is followed first; a relative one gives no version, since the working folder is not known.

- **What is taken.** A plain file of at most 64 KiB, not a link and not a pipe, whose `version` has the shape above
  and at most 64 characters. A file that is missing, larger, no JSON or without such a version gives no version and
  changes nothing else. The engine logs the kind of the failure, for all the panes together: at the first, at each
  change of kind, and at the first after any manifest was read.
- **When.** No read of the foreground opens the file: not the one `agent.list` waits for, not the coalesced one, not
  the one of ADR 0211. Once a read of the foreground is applied, the engine reads the file for each pane it found such
  a harness in, unless it has it. So the harness is shown first and its version follows, in a second `pane.updated`.
- **How often.** Once for a process. For each pane the engine remembers the last process it found this way, with its
  version or that it has none, until another such harness is in front of the pane or the pane closes. So the version
  is the one the package had when the engine first saw the process, also after the package was updated under it.
  After a restart of the engine it is read once more, and then a harness that was updated while it ran shows the new
  version.
- **A disk that does not answer** holds back the version of the harnesses of that pane, and nothing else. Each read
  has a thread of its own, one at a time for a pane, and it holds no lock, no shared worker, no request and no place in
  the order of the sends to the pane. It has no deadline: the thread stays until the disk answers, also after the pane
  closed.
- **What it is worth.** A program chooses the path it runs from, and so the file: it can say any version. It is a
  label, and nothing in the engine acts on it. Where contract 29 (R15) will use the release to choose the shape of an
  empty prompt, the screen still has to match that shape: nothing is typed, answered or approved for a version alone.

**Measured** on Linux only, by applying the rule to the recorded paths of the starts above: it gives the right version
for every global install, and for Codex in a project started by its native program. An install that says no version
in either place has none. **Not measured:** macOS and Windows. On Windows a program can name a path on another
computer (`\\host\share\...`), and reading the file would then open a connection to that host, as the person who
runs the engine; nothing was tried there.

**When it is read.** Never on a period for every terminal. A pane is read on demand (`agent.list`, and an
`agent.message` whose recipient may be a terminal, read every terminal unless the last read is younger than a
second) and otherwise only when it has printed since its last
read (or has just been adopted after an engine restart, so a harness already running and idle is labelled), a
change of the foreground program always printing, those reads coalesced to one per 2 seconds and only while an
app subscribed to events watches or the computer is kept awake only while an agent works (contract 27). An idle
shell costs nothing. A report of a pane's harness (section 3.1), and any output of a pane that holds one, make
the same coalesced read due with neither: a harness that died must not stay `working` because every app was
closed. ADR 0211 reads the one pane that asked without waiting for the 2 seconds, at most once a second. A pane
restored after an engine restart keeps the harness it had until it prints; one whose process ended loses it at
once. `agent.list` never fails for the sake of a terminal: with no supervisor, a supervisor that does not list
the `foreground` feature, or a read that fails, it answers with what is known. When a read is due it waits for
the supervisor's answer, which is bounded by the supervisor link's own timeout.
