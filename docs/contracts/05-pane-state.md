# Contract 05 · Pane state

Status: PARTIAL, decided by Caio on 2026-09-10. The agent pane (ACP) is
settled. The raw terminal pane awaits a data-driven EXPERIMENT;
this contract defines what the engine must prepare for that experiment.
One part of it no longer waits (2026-12-22): a harness that reports its own
state to the terminal is believed as a hint, by the rules of section 3.1,
which are decided and not built.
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

### 3.1 The state a harness reports (decided 2026-12-22, not built)

Some harness programs write their own state into the terminal's output, as an operating-system
command numbered 7501: `ESC ] 7501 ; key=value:key=value... ` ended by BEL or `ESC \`. It needs no hook,
no setting and no file. This is how a terminal pane has a state whoever started the harness in it,
and the only way for one the person started by hand.

**Measured** on Linux with the real programs in a real Soyeht pane (Claude Code 2.1.354, Codex 0.179.0,
OpenCode 2.2.5): 233 sequences in 12 runs, all of them read whole by the engine, usually within 0.2 s of
what they tell. Codex and OpenCode report always. Claude Code reports only when the terminal answers its
question first; ADR 0211 says who answers, when, and what happens when nobody does. Codex ran with
`--no-daemon`: the notes of the earlier run outside Soyeht say so, and the script of the run in Soyeht panes
passes it, though its notes do not. **Not measured:** plain `codex`, which may share a background program
between panes; any harness on macOS or Windows; Cursor Agent and Antigravity.

**A report is a hint, never permission.** Any program in the pane, a file shown with `cat` or a remote
machine can print one. It may change what the pane shows, and it may hold a message back. It never
authorises typing, approving, answering or running anything. For a message it can at most make the engine
look at the screen and the foreground (contract 29, section 6).

**Reading.** The engine finds the sequences in the output it reads from the supervisor, off the Core
lock, and the bytes go on to the clients unchanged. A sequence may be cut at any byte between two reads,
the two characters of `ESC \` included, ends either way, is cancelled by CAN, SUB or an `ESC` that starts
another sequence, and is dropped above 4096 bytes. Of a report the engine keeps the state, its `kind`,
its `app` and its `id`. **`msg` and `title` are dropped where they are read**: they carry command lines and
words of the conversation, so they are not shown, stored, sent or logged.

**Whose report it is.** The table that knows the harnesses holds the `app` name each one reports
(`claude-code`, `codex`, `opencode`). A report counts only when that harness is the foreground program of the
terminal. The engine then ties the report to that process, by its pid. A report whose `app` names
another program than the one that read shows is dropped, and so is a root report with none; one with an `id` and no `app` takes the
root's, as the protocol says. (`clear` carries no `app` and applies to what is held.)

A report can come before the engine knows the harness: one is written at its very start, and the foreground is
read only now and then. So a report that does not fit the program known to be in front is **kept aside**, the
newest of each `id`, and makes a read of the foreground due (below, "When it is read"). After that read it is
applied or dropped. Nothing is shown and nothing is typed on the strength of a report kept aside. It counts
among the 64 records below.

**Records.** A report with no `id` is the program's own (the root). One with an `id` is about a part of it:
a session, a screen of its start. A new report replaces the one of the same `id`, `clear` removes it and
those below it, and a `clear` with no `id` removes all. The engine holds at most 64 a pane and lets the
least recently changed go.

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
  that process: the shell, another program, or another run of the same harness;
- a pane with a live report is read again whenever it prints, **whether or not an app watches** (below,
  "When it is read"). A shell that gets its terminal back prints (seen 12 to 37 ms after a kill);
- a harness brought back with `fg` is `unknown` until it reports again;
- there is no time limit: a turn may take hours, and a harness may wait for days.

**Open: a wrapper that outlives the harness.** A `node` program that starts the harness as a child is itself read as
the harness, by its script, and it **still is, with the same pid, after the real program is dead** (Linux only, 6
of 6). Nothing then ends the last report: after a `kill -9` it was `working`, and it stays for as long as the wrapper
lives. A forged report would count too. How the real npm launchers behave is not known. If they end with their child,
nothing more is needed; if not, a harness recognised by its script will also have to show a living child in the
foreground group. That is not a rule yet.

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
One enum for both pane types: `starting`, `working`, `idle`, `waiting_for_you`, `cancelling`, `no_signal`, `recovering` (engine reconnecting to ptyd), `dead`, `unknown`. Each state carries `source` (`protocol | hook | osc | screen | none`) and `confidence` (0–1). `waiting_for_you` requires an open request, except in a terminal pane whose harness reports that it is blocked (section 3.1); `no_signal` neither clears a request nor releases the loop/`task_next`; `starting` never becomes `idle` without a real signal; for an agent pane that signal is the open session (`pane.session_started`).

## Exit status of a dead terminal
A terminal pane in the `dead` state carries `exitCode` when the supervisor recorded the process's
exit status (a pane adopted without one has none). Clients decide from it how the exit reads: a
status of 0 only informs ("Terminal process finished."), so a one-shot command such as an agent
sign-in ends clean; a positive status warns ("Terminal process exited with status N."); a process
that ended without a status (a negative value) warns too. `terminalNotices` of
`contracts/vectors/pane-state-presentation.json` fixes the cases that the Mac and desktop clients pass.

## The harness a terminal pane runs (ADR 0165)

A terminal pane has a harness when the foreground program of its terminal is one the engine knows: Claude Code,
Codex, OpenCode or Cursor Agent (not any other program, and not a harness in WSL, `tmux`, `ssh` or a container, whose
processes are not the pane's). The pane then carries `terminalHarness` with `id` (the registry id the apps know it by),
`name` and, when its install path carries one, `version`. It is absent while the foreground is a shell or anything else,
and `pane.updated` carries every change of it.

**What the supervisor reports.** `Foreground` (the `foreground` feature of the supervisor's welcome; an engine sends it only to a supervisor that lists it, and a supervisor that does not leaves every terminal without a harness) lists, for terminals the engine names, the programs
in their foreground, each with its pid, executable path and `argv`. On macOS and Linux it is the leader of the terminal's
foreground process group (`tcgetpgrp`); on Windows, which has no foreground group in a pseudo console, it is the
processes of the pane's job in tree order (a parent before its children, a parent id counting only when that process is
no younger than its child, since ids are reused), and the engine takes the shallowest known harness reached from the
shell only through shells and launchers, never one of a harness's own children.

**How the engine tells a harness.** By a table of data (`terminal_foreground/harnesses.rs`) over the executable path,
`argv[0]` and the script argument of a host program such as `node`. A program is a harness when, and only when:
(1) a file it runs (the executable, or the script of a host program) sits in an install layout of that harness
(`.local/share/claude/versions/`, `.local/share/cursor-agent/versions/`, `Caskroom/codex/`, `Cellar/opencode-v2/`,
`node_modules/@openai/codex/`, `node_modules/opencode-ai/`, and so on, as the spike measured them); or (2) `argv[0]`
is the bare command name, so the shell found it on the person's `PATH`; or (3) a file named like the command (the executable, `argv[0]`, or the script of a host program) sits in a
folder of the person's `PATH`: a harness installed with npm runs as `node` and the link npm made in a `PATH` folder, as
it was invoked (measured on macOS and Linux). A binary or script merely named like a harness in a project folder is none of these and
is not matched. The rule is a heuristic, and a wrong match only mislabels an entry of `agent.list`: it grants nothing,
and slice 3's check of the terminal's screen decides whether anything may be typed. For the same reason a run that is
not the interactive program (`-p`, `exec`, `--help`) is listed as the harness while it runs; the screen check decides
whether it can receive. Sign-in terminals of an agent pane are never read or listed. The matcher is tested on the shapes
as they were measured, and on look-alikes.

**What is reported.** A program is reported with its executable path (at most 1000 bytes), at most 8 arguments of at
most 400 bytes (`argv[0]` and the script argument are what the matcher needs), and at most 64 programs of a job; a job
read on Windows is read for at most 256 process ids. The whole answer is held to an eighth of the largest JSON frame:
a terminal whose programs do not all fit is marked `truncated`, and terminals past the budget are left out of the
answer. The engine keeps what it knew of a pane that is left out, and of one that is `truncated` and shows no harness
(none shown does not say none runs); a `truncated` answer that does show a harness is applied.

**The version.** Read from the install path, from the part (or the one after it) that follows the harness's
own install layout (`2.1.325`, `0.169.0`, `2026.09.02-c22c1a3`): three numbers joined by dots, with an
optional suffix. A version elsewhere in the path (a node manager's folder) is not read, nor one in a path the
supervisor cut short. No program is ever run to ask. A path that carries none gives no version. **Decided on
2026-12-22, not built and not measured:** an install through npm carries no version in its path, so there it
is read from the `package.json` of the harness's own package, beside the program. Which path the foreground
read gives for such an install, on each system, has to be seen first.

**When it is read.** Never on a period for every terminal. A pane is read on demand (`agent.list` reads every
terminal unless the last read is younger than a second) and otherwise only when it has printed since its last
read (or has just been adopted after an engine restart, so a harness already running and idle is labelled), a
change of the foreground program always printing, those reads coalesced to one per 2 seconds and only while an
app subscribed to events watches. An idle shell costs nothing. With section 3.1 (not built) a report of a pane's
harness, and any output of a pane that holds one, make the same coalesced read due with no app watching: a
harness that died must not stay `working` because every app was closed. ADR 0211 reads the one pane that asked
without waiting for the 2 seconds, at most once a second. A pane restored after an engine restart keeps the
harness it had until it prints; one whose process ended loses it at once. `agent.list` never fails for the sake
of a terminal: with no supervisor, a supervisor that does not list the `foreground` feature, or a read that
fails, it answers with what is known. When a read is due it waits for the supervisor's answer, which is bounded
by the supervisor link's own timeout.
