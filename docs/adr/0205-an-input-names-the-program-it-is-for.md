# ADR 0205: An input names the program it is for, and the supervisor checks before it writes

- Status: accepted. The engine sends one guarded input: the answer to a harness that asks whether its
  status reports are read (ADR 0211, `engine/soyeht-engine/src/terminal_status/answer.rs`). Typing a
  message with it is not built.
- Date: 2026-12-22
- Builds on ADR 0165 (a message is typed into a terminal harness, and the "guard checked at the
  instant of the write"), ADR 0122 (a feature of the supervisor's welcome), ADR 0007 (an input is
  written once), ADR 0003 (the supervisor's channel) and ADR 0086 (system calls live in
  `soyeht-platform`).

## Context

The engine will type an agent's message into a terminal pane where a harness runs that the person
started from a shell: a paste, a look at the screen, then the Enter. When the harness ends between
those steps, the shell behind it has the terminal, and what the engine writes next is a command
line. The engine asks what the terminal runs (`Foreground`) before it writes, but that answer is
old by the time its next request arrives. Only the supervisor holds the pseudoterminal, so only it
can look immediately before it writes.

## Decision

1. **`GuardedInput` is a request of its own.** It is `Input` with `expected_pid`, the `pid` of a
   program of an earlier `Foreground` answer. The supervisor takes every lock it needs, checks that
   this process still has the terminal, and makes the write its next step. When the process does
   not, or when the supervisor cannot tell, nothing is written and the answer is the error kind
   `foreground_changed`. A process with no terminal answers `wrong_process_kind`.
2. **What "has the terminal" means on each system** (`soyeht_platform::process`).
   - macOS and Linux: the process leads the terminal's foreground process group (`tcgetpgrp` on the
     master side), has not ended and is not suspended. A `Foreground` answer names the leader, so its
     `pid` is the number of the group. The second half matters: after a program ends, or is
     suspended (Ctrl+Z), the terminal goes on naming its group until the shell has seen the change
     and taken the terminal back. The state is read from `/proc` on Linux and with `proc_pidinfo` on
     macOS. On Linux a program that a debugger holds is refused too: a program suspended while it
     is debugged shows the same state. So is a program whose main thread has exited while others
     run, which shows as ended: the guard fails closed.
   - **The guard proves which group has the terminal, not which process reads it.** A program the
     harness starts in its own group (a tool that opens `/dev/tty`, a password prompt, an editor)
     reads the terminal while the harness still leads the group, and the guard passes. Whether the
     harness is the one that reads is what the screen says: rule 4 of ADR 0165, which the engine
     applies before it writes.
   - Windows: the process runs and is in the job object that holds what the pane started. This is
     weaker. A pseudo console has no foreground group, so a program that runs in the background of
     the pane passes. The engine must confirm from the screen that the harness is the one that
     reads the console, as rule 4 of ADR 0165 already asks. The question can always be put to the
     job, so there is no `Unsupported` answer; a process the supervisor may not open (an elevated
     one) is refused as one that has gone.
3. **An older supervisor fails closed.** The wire ignores a field it does not know, so an
   `expected_pid` added to `Input` would be dropped by an older supervisor, which would write with
   no guard. It cannot decode a request it does not know: it ends the connection and writes nothing.
   The engine must still look first. The welcome lists `guarded-input`; without it the engine holds
   the message, and never sends the same bytes as an `Input`.
4. **It is a feature and not a protocol version** (ADR 0122), so a running supervisor keeps its
   terminals over an engine update.
5. **Receipts.** An accepted guarded input leaves a receipt like any other, and a repeat of the
   operation is answered from it without a new check: the bytes were written. A refused one leaves
   none, since nothing was written, so the operation may be tried again.
6. **`Input` is unchanged.** Without `expected_pid` no lock is taken and no system call is made that
   was not before.

## The window that remains

No system offers "write if this group is in the foreground" as one step. The guard makes the window
small, and does not close it:

- **Between the check and the write** the program can end or be suspended. Its state is read last,
  so this is the time to the next system call, plus whatever the scheduler adds.
- **Between the write and the program's read.** The bytes wait in the terminal's input queue, which
  belongs to the terminal and not to the program. If the program ends without reading them, and does
  not discard its unread input as it restores the terminal, the next reader gets them. That is
  the shell. No check before a write can prevent this.

**A paste is often several writes.** The terminal takes what it has room for, and each write is
guarded apart. On macOS a terminal that nobody reads took 1022 bytes, so there a longer paste is
split as a rule; on Linux it took about 11 KB. The start marker is at the beginning of the first
write and the end marker at the end of the last, and a write can be cut inside a marker too.

What a shell does with what it finds, seen with zsh 5.9, bash 5.3 and `dash`:

| Left for the shell | zsh, bash | `dash` |
|---|---|---|
| An Enter alone | Submits its input line: empty, or what the person typed ahead | The same |
| A whole paste, both markers | On the input line; nothing runs **until the person presses Enter**, which runs it | **Runs its lines**, except the first (it starts with the marker) and the last (no line break yet) |
| A later part, the program having read the start marker | **Runs every complete line** | **Runs every complete line** |
| The start marker and some text, the rest refused | An open paste, below: nothing runs until it is closed and the person presses Enter | As a whole paste |

The older bash of macOS (3.2) knows no markers and does as `dash` does.

**An open paste.** bash shows nothing and takes every later key as pasted text, the person's Enter
included, until an end marker comes. zsh closes it by itself after a short silence and leaves the
text on the input line, where the person's Enter runs it. An end marker written later closes it in
bash. A shell with no open paste (zsh by then, `dash`, or any shell when the program had read the
start marker) gets a few stray characters on its input line, and runs nothing because of it.

**Text at the prompt.** "Nothing runs" holds only until the person's next Enter. A whole paste, and a
cut one once it is closed, waits on the shell's input line, and that Enter runs it: in zsh and in
bash, every line of it. At a shell that knows no markers the last line waits in the same way.

### What the supervisor guarantees, and what it leaves to the engine

- Each guarded input is checked on its own. `accepted` says how many of its bytes the terminal took,
  which can be fewer than were sent, or none; `foreground_changed` says none were. So the engine knows
  how many bytes of the whole paste the terminal took, and if the start and the end marker were among
  them. It does not know how many the program read.
- The supervisor does not know what a paste is. It adds no marker, finishes none, and removes nothing
  from the terminal.
- **After a refusal the engine writes no more of the text and no Enter**, and the message is the
  person's to look at (`needs_you`, ADR 0165). When the terminal took any of the text, that notice
  must say that text may be at the prompt, and to look before pressing Enter. The engine cannot
  clear it: a Ctrl+U or Ctrl+C with no guard goes to whatever has the terminal, where it can destroy
  what the person typed or stop what they run.
- **Closing an open paste is the engine's choice**, by a plain `input`, since the program that a
  guarded one would name is gone. It frees a bash that would otherwise ignore the person, holds no
  line break and so runs nothing itself, and costs those stray characters elsewhere. The counts say
  what it may write, in bytes of the whole paste:

  | The terminal took | The engine writes |
  |---|---|
  | Nothing of the start marker | Nothing |
  | Part of the start marker | The rest of the start marker and the end marker: an empty paste |
  | The start marker and nothing of the end marker | The end marker |
  | Part of the end marker | The rest of the end marker |
  | All of the end marker | Nothing |

  It goes to whatever has the terminal by then, which may be a program the person has just started.
  So it is written at most once, immediately after the refusal, never retried whatever its answer,
  and only when the counts show an open paste.
- **A terminal that is full is not a refusal.** `accepted` with fewer bytes than were sent, or with
  0, says that the program still has the terminal and has not read what is there. It leaves a receipt
  as any accepted input does, so the same `operation_key` gets the same count for ever and writes
  nothing. The engine sends each remainder with a new key, and bounds how often it tries. When it
  gives up on a harness that still has the terminal, and the start marker was taken, the harness is
  in an open paste and would take the person's keys as pasted text: the bytes of the table are
  still owed, as a **guarded** input and with a new key for each try.
- **A message that fits one write** is the safe one: at a shell that knows the markers nothing of it
  runs by itself.

**The harm that is left**, each time with a harness that ends or is suspended within the window:

- a longer message with complete lines in a later part: the shell runs them;
- a message of three lines or more at a shell that does not know the markers: it runs the inner ones;
- a message, or the first part of one, that waits at the prompt: the person's next Enter runs it if
  they do not see it. The notice is all there is against this.

How long a message may be typed is the engine's to decide with this in mind.

It is accepted because the alternative is the engine's own check, whose window is at least a round
trip between two processes, and because every part and the Enter are guarded apart: what follows the
end of the harness is refused, so what a shell can find is the little that was written just before.

**A reused number.** A process id can name another process once its owner has gone. For the guard to
pass wrongly, the new process must also lead the foreground group of this terminal, or be in this
pane's job, between the engine's `Foreground` and its write. The engine asks again before each
write, so the number it sends is recent.

## Considered

- **A field of `Input`**: refused, as point 3 says.
- **Stopping the harness's group (`SIGSTOP`) around the write**: the shell sees its job stop and
  takes the terminal, which causes the very change the guard looks for.
- **Discarding the terminal's input after a late change (`tcflush`)**: it would also drop what the
  person typed.

## Consequences

- The engine part (the message to a harness the person started) sends the paste and the Enter as
  guarded inputs. It treats `foreground_changed` as "this part was not typed", and goes by the counts
  of the parts before it.
- An empty guarded input is refused (`invalid_params`): `Foreground` is the question, and an input
  that writes nothing would only look accepted.
- A guarded input costs three system calls on macOS, two and a read of `/proc` on Linux, and on
  Windows a process handle and three questions. It also takes the lock of the pane's process, which a
  `Foreground` answer holds while it reads.
