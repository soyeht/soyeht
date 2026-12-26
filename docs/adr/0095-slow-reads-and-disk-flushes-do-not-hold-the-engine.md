# ADR 0095: A slow read or a slow disk does not hold the engine

- Status: accepted
- Date: 2026-10-18; the write to the segment file left the Core lock too on 2026-12-23 (see below)

## Context

Clicking a file in the sidebar took seconds on a busy Mac. The engine log of that session
showed three things at once:

- `file.diff` ran for 6.4 s (five `git` processes on a cold repository) and the `file.open`
  and `file.read` of the next clicks started only when it finished. ADR 0079 says an offloaded
  request "keeps its place in its connection's order": the connection read loop waited for the
  work before it read the next frame. The editor asks for a diff after every open, so a slow
  `git` delayed the text of the next file.
- The tick held the Core lock for 1.6 to 4.4 s (`engine.core_lock_slow purpose=tick`). Every
  shell pane's output was written to its segment file and flushed to the disk (`File::sync_all`,
  a full flush of the drive on macOS) inside the tick, before the supervisor was told it could
  drop the output. With many panes that is one flush per pane per tick, 100 to 300 ms when
  the disk is idle and seconds when the machine writes a lot.
- `file.diff` failed with `internal_error` in a folder that is not a repository, and every
  `file.read` of a large file copied the whole text twice and built it a third time to compare.

## Decision

**A read may overtake the requests behind it.** `Offload::concurrent()` marks a request whose
work runs while the connection goes on reading: the reply is sent when the work ends, and the
client matches it by id. It is set only for reads no later request depends on: `file.diff`,
`file.read` (when its page waits for colors, or is of a text the editor does not hold), `file.search`
(without a replacement) and `servers.local.list`. The one change among them is
`project.entry.delete`, which may take long and guards its path itself (ADR 0097). Every other offloaded request
keeps its place in the connection's order, as ADR 0079 says. A connection has at most
`CONCURRENT_OFFLOADS` of them in progress and then waits for one to end.

**The tick never waits for the disk.** The terminal path takes the output into the memory of the
screen and goes on; the output is readable at once. The write to the segment file runs off the lock
(see "The write leaves the lock too"), and once it is taken in the flush runs as a
background job (`Screen::take_durable`, `Core::acknowledge_when_durable`), one at a time per
pane, and the acknowledgement to the supervisor follows it. The supervisor keeps the output
until then, so a crash before the flush loses nothing: the engine drains it again from its
last durable position. A flush that fails is owed again by the next job
(`Log::restore_unsynced`), and so is an acknowledgement the supervisor refused after a successful flush;
a job that cannot start gives the owed flush back and logs it, and never stops the drain of the other panes. Creating a segment
and removing the oldest one owe the flush of the directory with the records, so a rotation does not wait for the disk either.
A pane that is not recorded is acknowledged at once. The output of an agent goes the same way since
2026-12-24 (see "Agents too").

**A folder that is not a repository has an empty diff.** `file.diff` answers with no hunks and
no blame, without starting `git`, when no folder above the workspace holds a `.git` entry. It
is not an error and needs no error code.

**A read of the buffer copies nothing.** `file.read` reads the lines from the document the
editor already holds (`Service::page`), which knows the text it is of without comparing a byte
(`TextBuffer::is_of`) and the number of its lines without counting them.

**The client reads the diff after the text, once per revision.** `EngineClient.loadEditorDiff`
asks only when the first page is held, after the revision has been still for a moment, and never
twice for one revision, so appearing again or switching tabs asks for nothing.

## The write leaves the lock too (2026-12-23)

The first form of this decision moved the flush off the lock and left the write under it: "the
write is only the page cache". On a spinning disk that other programs were writing to, that write
held the lock for up to 9.2 s, and for more than half of some minutes. What waits is not the copy of
the bytes: an append opens the file, cuts it to the recorded size (`set_len`), writes and closes, and
on ext4 `set_len` starts a journal transaction, which waits for the commit that a flush of **any**
file of the disk has under way. Measured with one append every 20 ms on a busy spinning disk, `open`
and `write` never took 1 ms, and `set_len` took up to 1.1 s beside flushes of the same file and up to
1.3 s beside flushes of another. A rotation (create) and retention (remove) use the journal as well.
No choice of calls makes a file system promise not to wait, so no file work stays under the lock.

- **Three steps.** `Log::prepare` gives the records their place in the files and `Log::commit` takes
  the result in, both under the lock and in memory only. `Append::write` does all the file work in
  between and refuses a thread that holds a lock (`Error::SegmentWriteUnderLock`).
- **Order.** The screen queues what it takes in (`screen::Recorder`) and `terminal_writes` writes, one
  write at a time for the whole engine, all that one pane has queued; the panes have their turn. The
  order in the files is the order of the queue, across a rotation too. A write runs on a thread of its
  own (`Background::run_alone`), so a disk that stands still takes none of the shared workers that read
  the output of the other panes. A pane with nothing to write costs nothing.
- **Readers.** The memory of the screen never lets go of output that is not in the files yet, so who
  attaches or replays reads it there.
- **Bound.** Output that waits is part of the live window, not more than it: at most `TAIL_BYTES`
  (2 MiB) and 1024 records per pane. At the bound the pane is not read any more: its terminal stands still,
  its program goes on, and the supervisor holds what it prints (8 MiB, and past that a declared gap, as
  for an engine that is away). It goes on when the disk has caught up.
- **Failure.** A write that fails is made again every second for as long as it takes, over whatever it
  left in the files. It is logged once per kind and when it recovers. The pane goes on showing its output
  from memory, up to the bound above.
  A segment file is there only while the one before it is whole: a write that is made again removes, newest
  first, the files past its first one before it changes a byte. So whatever moment the engine ends at, a
  torn record is in the newest file, which `Log::open` cuts, and never in one before it, where it would be damage (contract 07).
- **Close and stop.** The output of a terminal that closed is written for up to 30 s more. An
  agent's is not: nobody reads the log of a closed pane, and what was said is in the database. An
  engine that stops waits up to 2 s for all the writes. What is left is logged
  (`engine.terminal_output_not_written`).
- **What the supervisor was told, and a crash.** The acknowledgement still follows the write *and* the
  flush, so what was acknowledged is as durable as before. What changed is output that was shown and
  not acknowledged. It used to be in the page cache, and outlived a crash of the engine alone; now it can be
  only in the engine's memory (normally for one tick, at most the bound). The next engine reads it again
  from the supervisor, at the same offsets. It is lost where it was not before in one case: the engine and
  the supervisor are both killed, and the machine is not. Output past the supervisor's 8 MiB is a declared gap.

**Measured.** 20 shells, one printing 20 lines a second for 10 minutes, the old and the new engine side by
side with their `sessions` folders on the same busy spinning disk: the old one logged 212 slow holds and waits,
the longest hold 11.3 s, with 42 to 56 s of every minute after the first spent on segment files under the lock;
the new one logged none, and spent none. On an SSD neither had a slow hold. The price is processor time: about
0.7 % of one core for a pane that prints all the time (SSD, 2.3 % before and 3.0 % after), because a write is
a job of its own with a second pass through the lock.

**Not moved.** The synchronous reads of `Screen::read`. The flushes still share the four background
workers: enough of them on a disk that stands still delay the reads of the other panes, though not the
requests.

## Agents too (2026-12-24)

An agent's output was written and flushed under the lock, once per read, by a flush that takes seconds on
a busy Mac. It now goes through the same queue, writer and flush job as a terminal's, and no code of the
engine can write a segment file and flush it in one call: `Log::append` is gone, and
`tests/blocking_io_rule/segments.rs` refuses a new one.

- **What the supervisor is told.** An agent's messages are decoded from its output as it comes, before it
  is on the disk, and the state in the database holds the position they were decoded up to. The supervisor
  is told the lower of that position and the end of what was flushed (`Core::acknowledge_agent`), when
  either of them moves; the end of a flush does it for an agent at rest, which nobody polls.
- **A crash.** The position in the database can now be past the end of the log. The next engine reads the
  output again from the supervisor into the log, and decodes only what is past the position, so the
  conversation has each message once. When the process ended too, the next one starts past the end of
  the log (`sequence_base`), and what is between is a gap in the log. The messages are in the
  database all the same.
- **After a start** the supervisor is told nothing until this engine did a flush, which covers the files
  an engine before it left without one.
- **Bound.** The one above. An agent whose output the disk does not take is not read any further; what the
  person asks of it (a cancel, an answer, a message) still goes to it.

## Consequences

- Terminal output of every pane and every request keep flowing while a disk flush or a `git`
  command takes seconds. `tests/slow_disk.rs` and `tests/offload_order.rs` fail on the old code.
- The flush shares the four background workers with the other jobs. A flush that waits behind
  slow jobs delays only the acknowledgement; the supervisor keeps its output (8 MiB per
  process) meanwhile.
- A concurrent request can be answered after a request sent later. Clients that match replies
  by id (the Mac, iOS and desktop clients) are unaffected; a client that assumes replies in
  order must not send these requests without waiting for the reply.
