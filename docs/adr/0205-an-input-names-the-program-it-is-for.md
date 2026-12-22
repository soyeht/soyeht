# ADR 0205: An input names the program it is for, and the supervisor checks before it writes

- Status: accepted (the supervisor's part; the engine sends no guarded input yet)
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
     master side) and has not ended. A `Foreground` answer names the leader, so its `pid` is the
     number of the group. The second half matters: after a program ends, the terminal goes on naming
     its group until the shell has collected the exit and taken the terminal back. On Linux an ended
     leader is read from `/proc`; on macOS `getpgid` no longer finds it.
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

- **Between the check and the write** the program can end or be suspended. Whether it has ended is
  read last, so for a program that ends this is the time to the next system call, plus whatever the
  scheduler adds. For one that is suspended it is longer on Linux by the read of `/proc`.
- **Between the write and the program's read.** The bytes wait in the terminal's input queue, which
  belongs to the terminal and not to the program. If the program ends without reading them, and does
  not discard its unread input as it restores the terminal, the next reader gets them. That is
  the shell. No check before a write can prevent this.

What the shell does with the bytes in either case:

- **An Enter alone** (one `\r`) submits what is on the shell's input line. The paste went to the
  harness before it, so the line is empty, or holds what the person typed ahead in that instant.
- **A paste, at a shell that reads bracketed paste** (zsh, fish, bash from 5.1): the text is put on
  the input line and nothing runs. The Enter is a separate guarded input, sent later, and by then
  the shell has the terminal, so it is refused.
- **A paste, at a shell that does not** (`dash`, the bash 3.2 of macOS, `cmd.exe`): each line break
  inside the text ends a command, and **the shell runs those lines**. The first starts with the paste
  marker and is not a command it knows, the ones between the first and the last run as they are, and
  the last waits for a line break. This is the harm that is left. It needs a message of three lines or
  more, a shell of this kind, and a harness that ends within the window.

**Withholding the end-of-paste marker does not help.** A shell that knows the markers already runs
nothing without an Enter, and with no end marker it takes every later key, the person's own Enter
included, as pasted text. A shell that does not know them ignores both. So the engine sends a paste
whole, with its end marker, as one guarded input where the terminal takes it. The terminal may take
only a part: the rest is another guarded input, and when that one is refused the engine writes
nothing more, not even the marker, and the message is the person's to look at (`needs_you`,
ADR 0165).

It is accepted because the alternative is the engine's own check, whose window is at least a round
trip between two processes, and because the two writes are guarded apart: text and Enter reach a
shell together only if the harness ends inside the window of the first and the second check is
wrong as well.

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
  guarded inputs, and treats `foreground_changed` as "not typed".
- A guarded input costs two system calls on macOS and one read of `/proc` more on Linux, and on
  Windows a process handle and two questions. It also takes the lock of the pane's process, which a
  `Foreground` answer holds while it reads.
