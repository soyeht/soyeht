# ADR 0082: Bounded engine log and editor effect backoff

- Status: accepted
- Date: 2026-10-07

## Context

A developer Mac had an `engine.log` of 7.6 GB. Almost every line was
`engine.editor_effect_failed` for `action: watch`, `kind: internal_error`, on
a handful of file ids.

The cause was in two parts. First, the editor re-checks the disk of every open
file every 250 ms (`WATCH_INTERVAL_MS`). When the file or its workspace folder
no longer exists, `canonicalize` fails with `NotFound`, which the engine
reports as `internal_error`. Nothing changed after that failure, so every
following tick failed the same way, forever, and each failure wrote one line.
The autosave effect had the same shape on its own interval. Second, the launch
agent points the engine's stderr at `engine.log` and nothing ever trims that
file, so a loop like this one has no limit except the disk.

## Decision

**Backoff.** A failing editor effect (autosave or disk watch) waits twice as
long after each consecutive failure, up to 60 s. The attempt count is kept per
file and per effect in memory. A failure is logged only when the attempt
count is a power of two (1, 2, 4, 8, ...) or the kind of the failure changed,
with `attempts`, `retryInMs` and the `kind` (for an I/O error `io:` and its
kind, such as `io:NotFound`, never a path). When the effect works again the
engine logs one `engine.editor_effect_recovered` with the attempts it took, and
the count resets. A file that comes back (a branch switch, a moved folder) is
picked up on the next attempt, so there is no permanent give-up state to leave
behind. A day of failure logs about eleven lines per file instead of
350,000. The policy is the engine's `Streak` type (base, cap, attempts and
the last kind; `fail`, `next_delay_ms`, `succeed`), which ADR 0088 extended
from this editor-only `Backoff` to every engine loop that logs a repeating
failure. Log records carry only the class of an error (`kind`), never its
text, which can hold a path.

**Rotation.** When stderr is a regular file, the engine replaces it with a
pipe and copies the lines into `RotatingFile` at the same path. The
file rotates before a line that would pass 16 MiB, keeps four rotated files
(`engine.log.1` to `engine.log.4`), rotates only between lines so every record
stays a whole JSON line, and cuts any single line at 64 KiB. The most disk it
can use is about 80 MiB. A log that is already over the cap when the engine
starts is rotated at once, so it stops growing and ages out after four more
rotations. Panic messages and other stderr text go through the same pipe. When
stderr is a terminal or a pipe nothing changes. The launch agent files need no
change.

**Nobody waits for the log** (2026-12-24). One thread used to read the pipe and
write the file. While the disk did not answer it, the pipe (64 KiB) filled, and
then every writer waited: a thread that logs while it holds the Core lock
stopped the whole engine. Two threads do it now. The first only reads the pipe
into memory, at most 1 MiB of lines, so it never waits for the disk; the second
writes the file. When there is no room, lines are lost and counted, and a line
at the place of the gap says how many (`log.lines_lost`, `count`). The
lines lost are the newest: what was logged first says best how the trouble
began.

This is done on the reading side and not where a line is written, because not
every writer is ours: the message of a panic, a library and a program the
engine started write to the same pipe. The panic path needs no way of its own
for that reason: it writes to a pipe that is always read, and its report is
still written around the log (ADR 0127). A writer can still wait for the time
the first thread needs to copy 64 KiB of memory.

## Consequences

- One failing loop can no longer fill the disk, whether or not the code that
  loops has backoff of its own.
- A failure that lasts for hours is visible as a few lines with growing
  `attempts`, not as a flood.
- On shutdown the engine writes a marker line into the pipe and waits until the
  copy threads have passed it, so every line written before shutdown is in the
  file, but for those counted as lost, even when a process the engine started
  still holds the pipe or the host is slow. The wait is bounded (10 s) only
  against a disk that has stopped answering; lines still in the pipe or in memory
  after that are lost.
- A log on a disk that has stopped answering costs about 2 MiB of memory: the
  lines that wait and the ones being written, beside short copies of a line or of
  what was just read.
- A disk that refuses a line (it is full, or the file cannot be rotated) loses that
  line and the ones taken with it. The file is opened again for what comes next, so
  the log is back when the disk has room, with the count of what is missing.
- `ptyd.log` was not covered at first, since the supervisor writes a few lines per
  start. It is now (2026-12-24): both programs use the same rotation
  (`soyeht_platform::log::stderr_rotation`), whose own events are named `log.*` in
  either file. A supervisor bounds the file only once it holds the lock of its data
  directory, so one that finds another running never rotates that one's log. One that
  ends, because it failed or because its program was removed, waits for its last lines
  first.
