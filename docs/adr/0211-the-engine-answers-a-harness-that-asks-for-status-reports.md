# ADR 0211: The engine answers a harness that asks whether its status reports are read

- Status: accepted and built (`engine/soyeht-engine/src/terminal_status/answer.rs`). Not on Windows, where
  nothing is written until it is measured (below); the built code has run on Linux only, with a stand-in for the
  harness
- Date: 2026-12-22
- Builds on ADR 0205 (an input names the program it is for), ADR 0165 (which
  harness a terminal runs), ADR 0079 (nothing blocks under the Core lock), ADR 0122 (a feature of the
  supervisor's welcome), contract 05, section 3.1 (what a report means) and contract 29, section 6.

## Context

Some harness programs report their state (`working`, `blocked`, `idle`, `done`) in the terminal's output, as
an operating-system command numbered 7501. It is the only way Soyeht learns the state of a harness that the
person started by hand, since nothing is written into the person's files (contract 29, section 6).

Of the three programs measured, two report always. **Claude Code reports only if the terminal answers its
question.** At its start it writes `ESC ] 7501 ; ? BEL`, then asks for the device attributes (`ESC [ c`), a
question most terminals answer. It asks once per start.

Measured on Linux with Claude Code 2.1.354:

- the answer has to come before any answer to the device attributes, and soon: after 0.5 s and 1.5 s it was
  accepted (at 1.5 s 5 of 5 in a second round), after 2.5 s, 3 s and 5 s it was not (at 2.5 s and 5 s 0 of 25);
- the shortest answer, the question itself (`ESC ] 7501 ; ? BEL`), works as well as one that lists states;
- with no answer it never reports in that run, whether or not the device attributes are answered;
- before this decision nothing in Soyeht answered either question. No client answers the device attributes (ADR
  0194), so nothing gets ahead of ours on macOS and Linux.

**The danger is an answer that nobody reads.** It stays in the terminal's input, and the next shell shows it
as typed text. A probe printed the question by hand at a prompt and answered whenever the terminal was in raw
mode. At the pane's own shell nothing was left (0 of 900 tries). In a `bash` started inside `zsh`, text was
left at the prompt in 127 of 600. Why is not known. Raw mode is therefore no proof that the program that
asked is the one that reads.

## Decision

1. **The engine answers**, nobody else. No client and no supervisor answers this question.
2. **Only to a harness that needs it.** The harness table says for each harness if its reports depend on the
   answer. Today that is Claude Code alone. OpenCode asks too and reports the same with an answer, a late
   one and none, so an answer would add a write and gain nothing.
3. **Bound to the program.** When the engine reads the question in a pane's output it asks the supervisor for
   the foreground of that one pane (`Foreground`), off the Core lock, as the scan of contract 05 does. It goes
   on only when the program in front is a harness of point 2. It then writes the answer with the **guarded
   input** of ADR 0205, naming the `pid` it just read. A shell is never such a program, so no shell is
   answered, a nested one included. That follows from the rule; the 600 tries were not repeated with it, but a
   harness killed before the write left nothing at any shell, 150 of 150 (below).
   Questions cost **at most one read of the foreground a second for a pane**, however many are printed; one that
   comes inside that second waits for the next read, and point 5 still counts from when it was read. A process that
   was answered, or refused because time was up, gets nothing more while it is remembered (point 5). The read itself
   is not skipped for that: the harness that asks may be a new one, started since. **The cost:** a real question
   that comes shortly after a forged one is usually given up, and that run stays silent.
4. **The bytes** are fixed: `ESC ] 7501 ; ?` and the ending the question had (BEL, or `ESC \`). They hold no
   newline and nothing the program sent.
5. **Once, and in time.** One try for a process, so at most one answer. The engine keeps this in its memory, by
   process id, for the last 16 processes it tried in the pane, answered or refused alike (`REMEMBERED` in
   `answer.rs`). The next one pushes out the oldest, which can be answered again if it asks again. A restart of the
   engine empties this memory; a lost link to the supervisor does not. The engine gives up when it could not write
   within 1 second of reading the question: 1.5 s was accepted, and the time the bytes waited before the engine
   read them is not known. A question in output that the engine
   only catches up on (after it started, or found the pane again) is not answered, since its age is not known.
   For the same reason a report read that way is not applied (contract 05, section 3.1).
6. **It is not input of the person.** It is not a `pane.input`: it marks no draft (contract 29, R13), ends no
   question, gives no size back to the computer (contract 28, section 6) and leaves no row in the engine's
   record of inputs. It does take its turn among the pane's inputs, so it never lands inside a paste **of the
   engine** or between that paste and its Enter. A paste of the person reaches the engine as several inputs, and
   the answer can fall between two of them. If that turn does not come in time it is not written.
7. **A supervisor without `guarded-input` or `foreground` in its welcome gets nothing written.** The engine never
   sends these bytes as a plain input.
8. **The person's settings do not matter here.** Nothing is written to a file, and nothing is given to the
   harness at its launch.

### When the answer is late or withheld

That run of the harness stays silent until it is started again. Nothing is retried. The pane's state is `unknown`,
it is not in the needs-you list, and a message for it is held for the person to paste (contract 29, R18, reason
`by_hand`). Nothing is typed because an answer failed. The engine logs that it did not answer and the kind of the
cause, as it logs its other failed calls to the supervisor: the first failure, each change of kind, and then at
growing intervals. A question that is passed over is not a failure and is not logged: on Windows, with a
supervisor that lacks the guarded input, with no such harness in front, or from a process that had its one try. It
never logs the bytes of the pane.

### When the harness dies before it reads the answer

Measured on Linux only, with zsh 5.9.1, bash 5.3 and dash 0.5.13, and the real Claude Code killed at a chosen point.

- **Killed before the write**, the guard left nothing: 150 of 150.
- **Killed between the write and the read**, the answer reaches the shell, which gets `7501;?`. That was still so in
  16 of 20 kills 5 ms after the write, and in 1 of 20 at 20 ms (zsh, and bash inside zsh).

Nothing runs by itself in any of the three shells. What the person sees:

- **zsh** prints the text, drops it, and shows a new empty prompt. Enter runs nothing.
- **bash** keeps it on its input line, and **the person's next Enter runs it** as two commands, `7501` and `?`,
  normally "command not found" twice. But `?` is a file pattern: with one file named `w` in the folder, bash ran the
  program `w`, 10 of 10.
- **dash** shows nothing. If it tried to run the text is not known.

**The guard cannot close this**: the bytes were written while the harness had the terminal. It is accepted because the
window is some 20 ms once in the life of a process, the harness has to die inside it, the bytes are fixed and hold no
newline, and to run anything takes the person's own Enter at a bash that shows the text, with a file in the folder
whose name is one character and also a command. Without the answer Claude Code has no state at all. The short answer
also leaves less behind than one that lists states.

## Why the engine and not the supervisor

Both places were measured, with a stand-in that asks and times the answer, and with the real program.

| | Supervisor | Engine |
|---|---|---|
| Time to the answer, stand-in (median of 200) | 0.14 ms | 1.05 ms |
| Time to the answer, real program | 0.03 to 0.04 ms | 1.3 to 9.7 ms, accepted |
| Ahead of any client | always: it answers before it stores the bytes | yes in 200 of 200, while the engine runs and keeps up |
| Works with no engine running | yes | no |
| Knows which program is a harness | no: it knows pids and paths | yes, the table is there |
| New surface | a scanner and a write in the supervisor, plus a way to give it the harness table | none in the supervisor: two requests it has or is getting |

The binding of point 3 decides it. The supervisor cannot tell a harness from any other program without the
table, and the table changes with harness releases, while a running supervisor outlives engine updates. The
slowest answer of the engine in the table, 9.7 ms, is far inside the 1.5 s that was accepted. The table does not
include the foreground read and the guard. A second round measured **the whole path** with a prototype of this ADR
and the real Claude Code, on Linux only: about 2 ms in the one run made to time it, and up to 15.4 ms in the runs
that killed the harness.

What it costs: a Claude Code started while no engine runs, or while one restarts, is silent for that run.
With no engine there is also nobody to show a state or deliver a message.

## A later answer to the device attributes

If a client or the engine ever starts to answer `ESC [ c`, Claude Code will take an answer that arrives before
ours as "not supported". That change must then keep the output that holds the question from the clients until
this answer is written or given up. Nothing needs it today.

## Windows: held until measured

Nothing of this ran on Windows. By reading the source of the console, the older console built into Windows
answers the device attributes itself, at once, so it may be ahead of ours, and Claude Code would stay silent.
The newer one leaves them to the terminal. The two programs that report always do not depend on any of this,
only on their reports passing through. On Windows the guard is weaker as well (ADR 0205: the process runs in
the pane's job, which does not say that it reads the console). Until it is measured **no answer is written on
Windows**. The measurement must show, on builds 26100 and 26300:

1. the supervisor reads the three test sequences byte for byte (reports of both endings, and the question);
2. a program that asks reads our answer before any answer to the device attributes, and what the console
   answers by itself when nobody else does;
3. the real Claude Code reports after our answer;
4. nothing is left at the `cmd.exe` prompt when the harness ends right after it asked.

If 2 or 3 fails, Claude Code started by hand has no state on Windows, and its messages are held.

Seen since, on 2026-12-28 on build 26300 (ARM): the reports of Codex 0.179.0, which end in `ESC \`, and the question of
Claude Code 2.1.354, which ends in a bell, reach the engine as the programs wrote them. Points 2 to 4 are not measured.

## What a forged question can do

Any program can print the question. The answer goes out only while a harness that needs it is in front, once for
its process as long as the engine remembers it (after an engine restart, or after 16 other processes of the pane
had their try, a forged question gets one more), and holds nothing the program chose. The worst case is
nine or ten bytes sent to a harness that did not ask, and Claude Code swallows them. In 110 runs, on Linux only, with the answer given at many moments, nothing of it was left in the
input line and the model received exactly what was typed. A draft (15 runs), a turn at work (10) and an open
permission dialog (15) were untouched; the host was very busy during some of these 40, and they were not repeated.
An answer that came too late, or at the idle prompt, started no reports (0 of 40). One given 120 ms after the
launch, before the question, started them in 2 of 10 runs, which is what the answer is for.

**What the answer can do at worst**, forged question or not:

- A child of the harness that reads the terminal in the harness's own process group, a password prompt for example,
  can receive the answer in its place. It takes a question printed at that moment, in a process that has not had its
  one try. The child gets it once, as a few characters with no newline.
- The terminal may take only a part of the answer. The rest is not sent, so an unfinished sequence stays in the
  harness's input. What Claude Code makes of it was not measured.
- The guard is one step inside the supervisor, and not for the system. A process that exits between the check and the
  write leaves the bytes to the shell, with no newline, as measured above for one that dies before it reads them.

## Considered

- **The client that shows the pane answers.** It took 3.3 ms, but a pane nobody shows would get no answer, and
  two clients would give two.
- **Answer whenever the terminal is in raw mode.** The 127 of 600 above.
- **Raw mode, and the foreground is not the pane's own shell.** No gain was seen: 179 of 600 in the same nested
  shell, which has a process group of its own.
- **Give Claude Code its hooks instead.** That is the per-launch way, and it stays for a harness that Soyeht
  starts. For one started by hand it means writing into the person's files, which is not built
  for the launch (ADR 0165, for the owner to confirm).

## Consequences

- The answer is written for a Claude Code that Soyeht started too: its state is shown by the same rule
  (contract 05). Its messages still go by its hooks.
- Once answered, Claude Code stops animating the terminal's title (seen). The baseline rules of the pane-state
  experiment (ADR 0069) read that animation, so a recording made after this holds fewer of its marks.
- Its notifications do not change (42 runs, Linux only). In a Soyeht pane, which gives no terminal name, it sends
  none, answered or not.
- A Claude Code installed with npm, globally or in a project, was answered and reported, 108 of 108 (Linux only).
  Under `npx` it is not known as a harness, so it is not answered and stays silent, 75 of 75.
- A harness release that changes the question makes the harness silent, never wrong. The end to end run with
  the real programs (contract 29, A16) is what notices.

## Not measured

macOS (but for what is said below) and Windows with a real harness; what is left at the `bash` 3.2 of macOS and at `fish` when a harness dies
before it reads the answer; an answer ended by `ESC \` at a shell's prompt; Cursor Agent.

Changed since: Antigravity asks the same question (1.6.4, macOS, signed in, 2026-12-28), so the engine answers it
too, by the same rules. Another harness that asks is one more row with `asks_first` in the table of known harnesses.
