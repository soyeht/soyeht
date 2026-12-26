# ADR 0227: A commit is flushed off the Core lock, and whoever is told of it waits

- Status: accepted, not built yet. The pull requests that build it are at the end
- Date: 2026-12-24
- Builds step 4 of ADR 0147. Changes ADR 0004 (`synchronous=FULL`), ADR 0079 (what still runs under
  the lock) and ADR 0159 (where the engine ends itself). Contract 07, "Durability (R24)".

## Context

Every change is a SQLite commit made while the Core lock is held, and with `synchronous=FULL` a commit
returns when the disk has the log. So a slow flush holds terminal output, typing and every request. On
the Linux build host, under its normal load, commits held the lock for up to 1.6 s after the segment
writes and the checkpoint had been dealt with. The log was short in those runs, far under the 1000
pages at which a commit checkpoints it: the time was the flush.

The disk is shared, so one slow flush stops engines that have nothing to do with each other. In a run of
the engine's tests on that host, eight separate engines each logged one hold of 177 to 181 ms, of which
the commit was 177 to 179 ms, and all of them ended within 3 ms. Commits at the start of a test's engine
took up to 607 ms.

Commits beside a thread that flushes the same log, on that disk:

| | Commits | Over 100 ms | Over 500 ms | Worst |
|---|---|---|---|---|
| `FULL`, as today | 6857 | 157 | 21 | 1.70 s |
| `NORMAL`, flushed by a thread, same run | 6857 | 1 | 0 | 0.12 s |
| `NORMAL`, flushed without a pause, another run | 54 337 | 23 | 3 | 0.96 s |

What a commit promises is written in contract 07: nobody is told of a change that a power cut can
still take back. That promise needs the flush before the *answer*. It does not need it before the
lock is released.

## Decision

A commit is made under the lock and flushed off it. One thread, the **flusher**, flushes the log and
says up to which commit the disk has it. Whatever leaves the engine waits for that.

**Durability after this change is exactly today's, no weaker and no stronger: before anybody is told of
a commit, and before any effect of it, the same system call has been made on the same file.** The
proof is in "The same flush".

### Marks

- A **mark** is the number of commits the engine's connection has made. SQLite's `wal_hook` notes each one
  on the thread that made it, a write outside a transaction included, so no place that commits can be
  forgotten. (The hook is there already, for long logs. It can hold no state of its own, so it counts in
  the thread, as `hold_cost` does; the guard of the lock adds that count to the total when the hold ends.)
  A mark is of this process and is stored nowhere.
- **A frame** takes the mark as it is when the frame is queued: the commits of the holds before, and those
  this hold has made so far. A frame queued before the first commit of its hold can leave while the hold
  still runs, as it can today, and does not wait for that commit. One queued after a commit of its hold
  leaves after the hold: the flusher hears of the commits of a hold when it ends. The events of a
  change are made by its transaction and are queued after it.
- **Work** (an offload, a job, a push alert) takes a handle that the guard fills in when the hold *ends*.
  Work started before the commit it depends on, in the same hold, waits for that commit too.
- **An answer** takes the mark its hold ended with. An answer that no hold made (a full catalogue queue,
  the catalogue worker) takes the mark of the moment it is queued, which is not lower than that of any
  hold it was made from. No handler asks for a mark or names one.
- The flusher keeps the committed mark and the durable one. When they differ it takes the committed one,
  flushes, and makes it the durable one: at once, or, while the checkpoint job copies, when that has ended
  well ("Nothing reads the log again"). Commits made during a flush share the next one. It flushes as
  soon as there is a new mark, whether or not somebody waits, so what a power cut can take is never more
  than what the disk is busy with.

### What waits

| What leaves the engine | Waits for |
|---|---|
| The answer to a request, an error included | the mark its hold ended with |
| An event, a snapshot page, a request to a client (`web.command`) | the mark when it was queued |
| The work of a request, a job, a push alert | the mark its hold ended with |
| Terminal bytes, and the notices of a stream between them | nothing |
| The answers in "The short list" | nothing |

**Frames.** The writer of a connection sends the control frames in order and holds the first one that is
not durable. While it holds one it goes on sending the terminal queue. Event ids and their order do not
change: SQLite gives the id in the transaction, and a connection never sees an event before the ones that
came earlier.

- The answer to a `pane.stream.subscribe` that succeeds must come before the bytes of its stream. It goes
  into the terminal queue, in front of them.
- An answer with an attachment goes through the terminal queue too. It is put there only once its mark
  is durable, so it never holds the bytes behind it.
- A terminal frame can now overtake an event that was sent before it. That order was never promised
  (ADR 0147, step 2). A client checks the generation of a frame against its *subscription* and not against
  the pane it knows (`StreamPosition` in Swift, `streams.rs` in the Rust client, which Android uses). A
  pane that gets a new process has a new stream, and the engine ends the connections that follow the old
  one. So no frame of a new generation can reach a client that has not asked for it.

**The bound on what waits.** Frames that wait are charged to the 8 MiB of their connection as they are
queued, and one frame too many closes it as `slow_consumer`: both as today. The engine takes at most 128
local and 128 remote connections, so a stuck flush holds no more than a slow client does.

*A long replay.* `events.subscribe` queues up to 10,000 events in one hold, and today the writer empties
the queue meanwhile, so a replay of more than 8 MiB can pass. It must go on doing so while some newer
commit waits. So the flusher also says up to which *event* the disk has everything (each hold that
committed gives the last event id with its mark). A replayed event up to that id waits for nothing, and
only the few of the last flush do. Whether such a replay passes depends on how fast the client reads, as
today, and not on the disk.

**The connection reads on.** Today it reads no request while a snapshot is written or the work of an
ordered request (`pane.input`) runs. With a wait in front of both, `engine.status` would not even be read
while the disk is stuck. So while one of them waits for its mark, the connection goes on reading, answers
what is on the short list, and stops at the first request that is not. The order of the others stays.

**Effects.** An effect is anything outside the engine that the engine's records account for: bytes to a
process, a process start, a message to an agent, a confirmation to the supervisor, a push alert, a
dispatch, and the change or removal of a file.

An effect cannot run before its intent's mark, by construction:

- `Offload`, `Background` and the push worker accept work only together with the handle of a hold, and
  only their runners can start it.
- The runner needs a `Durable` value to call the work. The flusher's wait is the only place that makes
  one, and the type has no other constructor.
- The deadline of a request's work starts when its mark is durable. A slow disk does not use up the time
  of the work.

*The runner owns the work, not the connection.* Today the work of a request runs in the future that reads
its connection, and ends with it. That was nearly harmless, since it started at once. With a wait in front
of it, a client that gives up after 12 s would leave a durable intent and a stored answer, and no effect:
its retry finds the receipt (`repeated`) and starts nothing. So at the end of the hold the work goes to a
task of the runner, and the connection only waits for its result. The work starts when its mark is
durable, and its last step runs, whether or not the connection lives. A last step that needs the
connection (a stream, a pairing) finds it gone and ends, as one that comes late does today. If the
*engine* ends between the commit and the effect, the next one finds the intent, as after a crash today.

At most 256 works of requests wait for a mark at once, in the whole engine. While there are so many, a
request that is not on the short list is refused before it is handled (`storage_unavailable`). The
engine's own jobs need no such limit: each has a key and runs once at a time.

*The exceptions* start through a function of their own whose argument is the reason:

| | Why it need not wait |
|---|---|
| Reading the output of a process (`terminal_drain`, `read_ahead`) | the supervisor keeps what is read until it is acknowledged |
| The job that flushes a shell's recorded output and acknowledges it (`terminal_drain`) | the acknowledgement depends on the flush of the segment file, which the job makes itself. No commit is involved |
| Reading a slice of a replay from the disk | it changes nothing, and terminal output waits for it |
| The checkpoint job | it waits for a flush by itself, behind its fence |
| Asking Tailscale who sends a `hello` | it changes nothing, and `hello` is on the short list |

Everything else the engine tells the supervisor waits, the requests of `send_later` too: an agent's output
is acknowledged after a commit, and a confirmation or a size follows one. A source rule in
`tests/blocking_io_rule.rs` counts the exceptions per file and fails on a new one, on one without a reason,
and on a thread or a task started outside the runners that is not in its list.

*Files changed under the lock.* A handler that commits and then removes or writes a file in the same hold
has run an effect before its mark. Today the commit was durable by then. The rule's table of file work
under the lock gets one more column: whether the file work comes before the commit it belongs to, or
after. Work that comes after moves to a job. The replacement journal of `file.search` is the first to
look at. The second pull request lists every such handler, and the rule counts them: one that stays needs
a written reason.

**A repeat.** A request that comes again with its idempotency key while the first is not durable yet
finds the receipt in the database. Its answer is the stored one, and it waits for the mark of its own
hold, which is not lower.

**The short list.** A read does not answer before the flush of what it saw. Otherwise a person could see,
and act on, something that a power cut takes back. These do not wait, and contract 07 will name them. All
of them must work while the disk does not:

| | What it can tell too early, and what a power cut then costs |
|---|---|
| `auth.challenge` | the engine's id, from the first start of the profile |
| The answer to `hello`, a welcome or a refusal | see below |
| `engine.status` | versions, whether the supervisor is connected, reachability, the id of the database and the generation, which the start flushed before anybody could connect |
| `pane.stream.subscribe` that succeeds | the stream id, the generation and the offsets of a pane the client already knows. If they are of a process started a moment ago, the power cut ended that process too |

*`hello`* also tells the role, the connection's id, the engine's proof, the name of the machine, and in
`capabilities` whether push is set up and whether pairing asks for a code. Its hold reads the devices, the
panes and the agents, and can record the network node of a device. So it can accept or refuse a device, or
an agent's binding, on a change that a power cut takes back. An accepted device whose pairing is lost has
to pair again. A refused one whose revocation is lost is accepted again after the power cut, and the
person who revoked it was never told that it was done. A binding belongs to a process that the power cut
ended. Nothing that was typed or stored depends on any of them, and everything the client asks next waits.

A refused subscription waits as any answer does: "Pane not found" would tell of a close that is not
durable. The answers to `engine.status` and to a subscription go through the terminal queue, so they pass
an answer that waits. The challenge and the answer to `hello` are the first frames of their connection.

### A flush that is slow, or never ends

The wait has no timeout: no answer, event or effect is let through because time passed. What a client
sees is what it sees today when a commit hangs, except that the terminals go on:

- A request waits. After `requestTimeoutMs` (12 s) the client closes the connection, connects again and
  sends a change again with the same key. The new connection gets its welcome, and its snapshot waits, so
  the window says that it is reconnecting until the disk answers.
- `engine.status` says it, on an old connection and on a new one: `db.flushWaitingMs`, how long the oldest
  commit has waited, for its flush or for the end of a copy. It is absent when nothing has waited for a
  second.
- The log says it once when a flush passes one second (the kind is "slow flush"; the name of the line
  comes with the code), and once when it has ended, with how long it took. The tick looks, since the
  thread that would say it is the one that is stuck. The minute summary of the lock gains the flushes: how
  many, and the p50, p99 and longest time from commit to durable.
- The answer to a person who revokes their own device can be lost. It is the last frame of the
  connection and has 5 s (`close_after_answer`); after that the connection closes without it. The
  revocation stands as soon as the disk has it.

This holds as long as the engine makes few commits meanwhile. When the log reaches 1000 pages, or 4000
while the checkpoint job runs ("The checkpoint job"), the commit waits for the same disk under the lock,
and the terminals stop as well, as they do today from the first commit. That wait has no bound in time. On
a disk that hangs `engine.status` stops with it, since it needs the lock too: a client then sees an engine
that does not answer.

### A commit that fails, and a flush that fails

They are two cases, and only the second one is new.

**The commit fails under the lock** (the disk is full, or it cannot be read or written). As today: SQLite
undoes the transaction and `Store` returns `DiskFull` or the SQL error. The request is refused as
`disk_full` or `internal_error`, no event goes out, no effect starts, and the engine goes on. Work the
engine started itself logs the failure once for each change of kind (`engine.subsystem_failed`,
`engine.storage_or_supervisor_error`). A full disk almost always ends here, because the write of the log
is what finds no room.

*Memory after a failed commit.* A handler is to change what is in memory only after its commit, so that a
failed one leaves nothing to undo. The barrier does not depend on that. A handler that changes memory
first has the fault it has today when its commit fails: memory shows a change that is not stored, until
the engine starts again. Nothing here makes that better or worse, but it must not stay a matter of
reading the code, so the first pull request adds a test: it sends each method that changes something to
an engine whose store refuses every commit, and what the engine then answers to reads must be what it
answered before. The methods come from the generated list, so a new one fails the test until it has a
case. A handler that does not pass is corrected there.

**A flush fails.** With `FULL` this was the same refusal. Now memory and later commits already have the
change, and nobody was told. It cannot be tried again: after a failed flush a system may drop the pages it
could not write and report the next flush as good. So the engine is over:

1. Whoever saw it first sets **"the storage failed"**, before anything else. It is one state for the
   process, it is never taken back, and what it stops is in "Nothing reads the log again", below.
2. No mark becomes durable any more. Every answer, event and effect that waits stays unsent.
3. The failure is logged by its kind.
4. The Core lock gives `Core` to nobody any more, as after a panic (ADR 0159): it looks at the state
   each time it is taken. So there is no further commit, and nothing new can wait for one.
5. `Hooks::end_process` ends the process with status **74** (`EX_IOERR`), apart from 70 (the poisoned
   lock) and 1 (a start that failed). The lines on their way to the log are written out first, with a limit
   on that wait, in one function that both ends use: `std::process::exit` does not wait for the threads
   that carry standard error to the log file, so today the line of a poisoned lock can be lost. A test
   through `Hooks` covers both.

**Every flush has a reader of its result.** These are all of them after the start, and each failure has
the end above:

| Flush | Where | How its failure is seen |
|---|---|---|
| The log after a commit | the flusher | the result of the call |
| The log's header, when the log starts again | under the lock, inside the commit | the commit fails with `SQLITE_IOERR_FSYNC`. The one place in the store that turns an SQL error into its own (`From<rusqlite::Error>`) sees that code and sets the state below at once: the guard of the lock lends the thread its handle for as long as the hold lasts |
| The log and then the database file, in the checkpoint job | off the lock | the job's error is `SQLITE_IOERR_FSYNC` |
| The same two, in the checkpoint inside a commit | under the lock, only when the log has passed 1000 pages | `wal_hook` sets the same state. Today the error is dropped (`let _ =`) |
| The same two, in the checkpoint when the engine's connection closes at a clean stop | after the last flush, with no lock | SQLite tells nobody. Nothing is lost by it: the commits are flushed already, a flush that fails keeps the log, and the next start recovers it |

SQLite gives one code for a failed flush of either file, and they need not be told apart. For the database
file alone a second try would do, since the log still has every page and the next checkpoint writes them
all again. But it is the same disk, and one rule is better than a guess. **No room** is another code: a
write that finds none is `SQLITE_FULL`. Then nothing is lost, the log still has everything, and the
checkpoint is tried again as today. The same goes for a write that fails (`SQLITE_IOERR_WRITE`).

**Nothing reads the log again.** A page of the log that the system has dropped reads back as the bytes
that were there before, and SQLite compares the checksums of the log only when it recovers it at a start.
A checkpoint that reads such a page puts old bytes into the database file. That is not the loss of the last
commits, it is damage. So once the storage has failed:

- *The checkpoint job copies only what the flusher has flushed.* With `FULL` this needs no care: SQLite
  puts the frames of a commit into its index after their flush, so another connection never sees a frame
  that is not flushed. With `NORMAL` they are in the index at once. So the job puts up a *fence*. In this
  order:
  1. Under the small lock, which the flusher holds during its call, it looks whether the storage has
     failed, and sets **"the job runs"**.
  2. It opens a second connection, begins a transaction and reads one row, and keeps that read open.
     (`BEGIN` alone takes no snapshot.)
  3. It *asks* the flusher for a flush that begins after that read. The flusher makes it also when no
     commit waits: an engine at rest has none, and the job would wait with its fence up until the next one.
     The flush is made on the descriptor the flusher has had since the start.
  4. If it was good, the job sets **"the job copies"**, runs the checkpoint in `PASSIVE` mode on its own
     connection, and writes the result into the state. Only then do both words end, and the fence closes.
     All of it is on the job's own thread. (On main the end of the job is applied under the Core lock, in
     `store_checkpoint.rs`. If "the job runs" ended there, a commit that waits for it would hold the lock
     that its end needs.)

  A `PASSIVE` checkpoint never copies a frame that is newer than what an open reader sees. So all it can
  copy was flushed, with a result that somebody read, whatever fails during its own run. When the fence
  finds a log that was copied already it blocks the checkpoint altogether, and there was nothing to do.
- *No mark becomes durable while the job copies*, on every system. The flusher may flush meanwhile, but it
  says so only when the job's result is in the state, and never if that is a failure. The reason: the
  checkpoint begins with a flush of the log of its own. Linux tells each open descriptor of a failed write
  once. Neither Apple nor Microsoft says so, and nobody here has tested it. If the job's flush were the
  only one that is told, a flush of the flusher beside it could return good for a commit that the disk does
  not have. With this rule the design leans nowhere on what a system tells a second descriptor. It costs
  time: an answer to a change made while the job copies waits for the end of the copy, two flushes and the
  pages. The measurement counts these answers and gives the longest wait. (The flush of the log's header,
  inside a commit, needs no such rule. The log starts again only when all of it is in the database file and
  that is flushed, so a report it takes can be of no commit that still waits.)
- *The checkpoint inside a commit* copies frames that no flush has seen yet, its own commit among them. It
  relies on its own flush of the log, so no other flush of the log may take the report of a failure from
  it. `wal_hook` looks first, without the small lock, whether the storage has failed and whether the job
  runs, and does nothing in either case. (While the job runs its fence would hold SQLite back anyway. The
  one exception is a log of 4000 pages, below.) Then it takes the small lock, looks at both again,
  checkpoints, and keeps the lock until a failure is in the state. If the second look finds the job
  running it lets the small lock go *before* it does anything else, above all before it waits at 4000
  pages: the job needs that lock to end. Waiting for the flusher there adds no new kind of wait: this
  checkpoint flushes the same file next.
- *A connection that closes.* SQLite checkpoints when the last connection to a database closes, and reads
  the log for it. Every connection of the store has that turned off by the first call after it opens,
  before any `PRAGMA` (`SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE`; `set_db_config` of rusqlite 0.40.2 has it with
  no feature of its own). One function of the store opens connections, and a source rule allows
  `Connection::open` nowhere else for `soyeht.db`, the test's `DatabaseProbe` included. A clean stop turns
  it on again for the engine's own once its last flush was good, so a stopped engine leaves its files as
  today. An engine that ends with 74 closes nothing.
- *A failed engine in its first minute* reads nothing from the database (below).
- *The hold that is running* when another thread sets the state may still read a wrong page and commit what
  it made of it. Nobody is told, since no mark becomes durable. And the next engine cannot meet it: the
  frames of that commit come after the page that was dropped, and the recovery stops there, at the
  checksum.

*What this rests on in SQLite.* Read for this text in the source that is built in, 3.53.2 (`sqlite3.c` of
`libsqlite3-sys` 0.38.2; the names of the files are those of SQLite's own tree):

| | Where |
|---|---|
| A checkpoint on a connection that has any transaction open is refused with `SQLITE_LOCKED`. So the fence and the checkpoint are two connections | `btree.c`, `sqlite3BtreeCheckpoint` |
| A commit writes all its frames, then (with `FULL`) flushes, then enters them in the index, and writes the index header last. A reader's snapshot is a copy of that header, so it holds whole commits | `wal.c`, `walFrames`: `sqlite3OsSync`, `walIndexAppend`, `walIndexWriteHdr`; the reader in `walTryBeginRead`, through `walIndexReadHdr` |
| A reader's mark is at or below the end of its snapshot, and it holds a shared lock on the slot of that mark | `wal.c`, `walTryBeginRead` (`assert( mxReadMark<=pWal->hdr.mxFrame )`) |
| For each mark below the end of the log a checkpoint tries the exclusive lock of its slot, and when that is busy goes no further than the mark | `wal.c`, `walCheckpoint` (`mxSafeFrame = y`) |
| These locks hold between two connections of one process too | `os_unix.c`, `unixShmLock`: the counts in `aLock`, which all connections to the file share, are looked at before the system's lock. `os_win.c`, `winShmLock`: it goes through the connections in `pWinShmList`, or else each has a handle of its own, and the system keeps two handles apart |
| A reader that finds the whole log copied holds slot 0. The checkpoint asks for that slot before it flushes or copies anything, gets `SQLITE_BUSY`, and in `PASSIVE` mode returns success | `wal.c`, `walTryBeginRead` and `walCheckpoint` ("Reset the return code so as not to report a checkpoint failure") |
| A checkpoint flushes the log on its own connection's descriptor before the first page it copies, and copies none when that fails. What it copied counts only after the flush of the database file | `wal.c`, `walCheckpoint`: `sqlite3OsSync(pWal->pWalFd)`, the loop on `rc==SQLITE_OK`, `nBackfill` |

A new version of SQLite is a reason to read them again. The tests of "Nothing reads the log after it" fail
if the first six stop being true, and the source rule names the version beside the fence.

**A look at the file after a failure.** By the rules above there should be no damage. A system can still
say that a flush was good when it was not. So an engine that ends with 74 leaves the mark that makes the
next start look at the database file before it does anything else with it. The mark, the look, what a
person has when it finds damage, and the three choices are an ADR of their own, "A damaged database waits
for the person's choice", and pull request 2a. They are there before the switch and do not depend on it.
This one adds:

- *One more cause of the mark.* Before the process ends with 74 it writes it, if the disk still takes it.
  A failed flush, which 2a only notes, then ends the engine; an SQL error that says damage is noted as
  before.
- *Its place in the start.* The look comes after the rewrite of the log (next section) and before the
  probe. A disk that fails during it is a failure of the probe: `storage_unavailable` or `disk_full`,
  tried again.
- *An answer meanwhile.* The look can take most of a minute for a gigabyte (2a has the numbers). With 2a
  alone the engine does not listen while it looks or while it waits for the choice, and a window says that
  the engine is not running. With 3 a start that finds the mark listens first, as the refusing engine of
  the next section, and looks then. Its kind is `storage_unavailable`, whose words have to be true for
  both: the engine cannot use its storage at the moment, and goes on by itself. The connection that looks
  reads the engine's id first, for the greeting; whoever connects before that gets the refusal as its
  first message.
- *Damage has a code on the wire.* **`storage_damaged`**, with its own words. It is never called
  `storage_unavailable`, which says that the disk is the trouble and that the engine goes on trying. After
  damage the probe is not tried again: the engine refuses with this kind until the choice is there.
  `SQLITE_CORRUPT` and `SQLITE_NOTADB`, wherever the probe meets them, are this kind.

**Who starts the next engine.** The service (ADR 0114, contract 13): one second later on macOS and Linux,
within a minute on Windows. No definition excludes status 74. Without a registered service, the window on
Linux and Windows starts one (ADR 0102). On a Mac without one the engine stays down, as in ADR 0159.

**What lives on.** The processes of every pane belong to the supervisor, which keeps up to 8 MiB of
output for each until the next engine takes it. Recorded output is not in question: the engine
acknowledges it to the supervisor only after the flush of its own file (ADR 0004).

**What a client shows meanwhile.** The connection closes. The Mac, the phone and the desktop say that
they are reconnecting, keep what they have, and connect again. A change that was never answered is sent
again with its key: if the disk has it, the stored answer comes back, and if not, it is made now.

### The next engine, and a disk that stays broken

**The first thing a new engine does with the database is to make what it found durable.** What it reads
back may be only in the system's memory, left there by the engine before it. After a flush that failed, it
may be there and marked as written, so that no later flush would write it. So before SQLite opens the log,
the engine writes the whole log over itself, byte for byte, and flushes it. A power cut in the middle
leaves the same bytes, on the assumption SQLite makes too (that a write does not damage what is beside
it). Pages the system has dropped read back as they are on the disk, and the commits in them are gone, of
which nobody was told. The same step covers an engine that was killed. Its conditions:

- *Nobody else writes the log.* It runs while the engine holds the lock of its data folder
  (`lock_singleton`), and no other program of Soyeht opens the database: the command line has the store
  only for its tests. A program of somebody else that writes to the database meanwhile is not supported.
  The scripts of the gate (`e2e_agents.py`, `e2e_writing.py`) do open it from Python. While an engine runs
  they only read; `e2e_agents.py` changes one row, with the engine stopped. A reader is safe beside the
  rewrite, which changes no byte. If one is open while an engine starts, SQLite does not recover the log
  but uses the index that is there; that is right for a disk that works, which is what those runs have.
- *No connection of this process is open*, in the first try or in a later one: the one that reads the id
  for the greeting is closed before the probe is tried again, and a probe that failed closes its own.
  Neither close checkpoints (above). So each try is the first to open the database, and SQLite then throws
  the index away and recovers the log, checksums and all.
- *It goes in pieces* of 1 MiB, since the log has no upper limit: a reader or a slow checkpoint keeps it
  from starting again for as long as it lasts. There is one flush, at the end.
- *The file* is opened without following a link, as `Store::open` refuses one in place of the database. A
  link there is a failure of the probe. A log that is not there is nothing to do. An error
  while it is read or written is a failure of the probe.

*The database file after a checkpoint whose flush failed* needs nothing of its own. SQLite does not record
the frames as copied, and the index is made anew at the next start, so the log stands in front of the old
pages, and the next checkpoint writes them all again.

**The probe.** That rewrite, opening the store (with its migration, as at any start) and one commit made
with `FULL` are together the *probe*. It comes before everything else of a start, and starts no thread, no
watch, no job and no link to the supervisor. Its commit is a row of its own in the metadata, so a probe
that is repeated uses up no engine generation. A flush that fails in it, that of a checkpoint inside its
commits too, is a failure of the probe and not the state "the storage failed", which begins with `Core`.

A migration first makes a backup of the database, under a new name each time. A probe that is repeated must
not fill the disk with them: the process keeps the name of the backup it finished and uses it again, and a
try that does not finish its backup removes the file.

**If the probe fails, the engine stays up and refuses, and tries the probe again** (not after damage: it
then waits for the choice). Nobody has been told
anything by then. This is also the answer to an engine that is started on a disk that is already full:
today it ends with status 1 and the service starts it every second for ever.

- It holds the engine's lock and listens as usual, without a `Core`. The listeners (the local one, the
  fixed addresses, and the one that follows the tailnet) belong to the process and start once. What serves
  their connections is first the refusal, and later `Core`. **The `hello` of a client on this computer and
  `engine.status` answer**, so it connects and can say why nothing works: `engine.status` has the kind in
  `db.unavailable` (absent while the store works), `ptyd.connected` is false and the generation is the
  last one read. Every other request is refused with the same kind: `disk_full`, `storage_damaged`, or
  `storage_unavailable` for any other failure. The type of the field is `ErrorKind`, so there is one list
  of names, and the engine fills the field and the errors from one value. The words a client shows for
  each are in the shared texts of `x-clientPolicy`.
- `engine.ready` is printed when `Core` serves, and not before. A refusing engine says so in the log
  through the `Streak` below. The window's own start (ADR 0102) waits for the socket and not for that
  line, so it ends when the refusing engine listens, starts no second one, and shows the words. A test rig
  that waits for the socket goes on, and its first request fails with the kind.
- **The `hello` of a paired device is refused** with the same typed error, and the devices are not read. A
  row of theirs that is read wrongly would answer `unauthorized`, and a client forgets its pairing on that
  word. So an engine without its storage never says it. The device shows the words of the kind and connects
  again.
- **An agent's `hello` is refused** in the same way. It is bound to a pane, and an engine without
  a `Core` has no panes. Nothing of the pane is lost by that: its program goes on in the supervisor (below)
  and its binding is good again when the engine is. A `soyeht-mcp` that runs answers each tool call with
  the error and its words, and connects again at the next call. One that is started meanwhile ends with
  the error, so the harness shows its server as failed. `soyeht message` prints the words and fails.
- The probe is tried again on the backoff of a `Streak`: after 1 s, then twice as long each time, at most a
  minute. The same `Streak` logs the first failure, a change of kind, and the recovery.
- **The hooks a harness runs do what they do when no engine runs**, so a harness is never blocked:
  `soyeht __session-hook` prints `{}` and ends with 0, and `soyeht __experiment-hook` writes the error to
  standard error and ends with 1.

**A database that cannot even be read.** The greeting needs one thing that is in it, the id of the engine.
After a failed probe the engine reads it, with the generation, on a connection that cannot write, keeps
the copy and closes the connection. It does that until it has them once. A full disk usually still gives
them. When they cannot be read, the engine has no true greeting to send: `auth.challenge` names the
engine's id, before `hello`, and a client takes another id for another engine. So in this one case the
first message of a connection is the refusal, in place of `auth.challenge`: an error with a null id, as
the last message to a slow client is, and then the end of the connection. `engine.status` cannot be asked
there. The refusal is the whole message, and it has the kind that `db.unavailable` would have.

A client reads it as "the engine is there, its storage is not". It keeps everything it holds for that
engine, the pairing included, shows the words of the kind, and connects again on its usual backoff. It
never takes it for another engine, a version that is too old or a lost pairing. The refusal is not
signed, and need not be: all it can do is make a client show a sentence and try again. A client from
before this says only that the connection failed, and tries again as well: it was given no id and no
`unauthorized`.

**When the probe passes, the rest of the start runs, once, in the same process.** Nothing is repaired or
carried over: this is a normal start, and it builds the whole `Core` from the database and the supervisor.
It takes the next generation, reads the panes, the agents and the tasks, connects to the supervisor,
adopts the processes that live and takes what they printed since the last acknowledgement. Then the
engine closes the connections that were made before, which know no pane and no event. Each client connects
again and asks for its events or a snapshot, as after any start.

Only the probe is ever repeated, so no thread, watch or link exists twice, and what the process keeps in
statics (the poisoned lock, the slow holds, the build it is) is set up once.

**A disk that fails later.** That is a storage error in the rest of the start, or a failed flush at any
time after it. The process then has threads and watches that cannot be taken back, so it does not try
again: it ends with 74. If it is younger than a minute it first *behaves as the refusing engine until the
minute is over*: it closes the connections it has, greets new ones, gives the kind, and refuses the rest.
It does that from copies of the id and the generation taken at the start, and reads nothing.
No commit and no effect can happen, since the Core lock gives `Core` to nobody. So a client can read why,
and the window finds an engine and starts no second one. The minute bounds the loop: a service or a window
starts at most one engine a minute on a disk that passes the probe and then fails, and each says why.

**Meanwhile the programs in the panes go on**, since the supervisor holds them, and it never blocks one
because nobody reads:

| | What is kept | What is lost |
|---|---|---|
| What a program prints | the last 8 MiB of each process since the last acknowledgement, in the supervisor's memory | what is older, the oldest first. The supervisor says from where to where, the engine records it, and the client shows a missing section (contract 07) |
| What an agent sends | the same 8 MiB; its unanswered questions are kept apart, up to 8 MiB more | as above, with a message in the conversation (ADR 0023). A question past its own limit stops that agent with a notice |
| The end of a program | its last output and its exit status | nothing |
| What a person types | nothing: a key needs the engine, and is refused | the client says so; nothing is typed later on its own |

The engine takes no output while it refuses. It could show it, but could not record it, and output that is
acknowledged without being recorded would be lost without a mark. What was recorded before is untouched.
The supervisor does not need the database, but its own registry is a file on what is usually the same
disk: while that is full it refuses to start new processes, as today, and keeps those it has.

Showing the panes read-only in this state was considered. It needs a `Core` whose start may write nothing
(it records its generation, the panes it lost and the agents it interrupted), for a screen on which
nothing can be typed, since typing needs a commit. It can be added later.

### Stopping

A clean stop, a restart for an update and an uninstall on macOS and Linux are the same path: the stop
request, then `server::run` winds down. The order is new:

1. The connections are read no more.
2. The outcomes of inputs that wait are recorded (a commit).
3. **The log is flushed to the last commit.** If that fails, the engine logs it, sends nothing more and
   leaves with 74. No checkpoint job starts any more. One that copies is waited for, since no mark becomes
   durable before its end.
4. Work whose mark this makes durable starts, and the confirmations go to the supervisor, within the 2 s
   they have today. A confirmation lets the supervisor forget an input, so it must not come before the
   flush of the receipt: after a power cut nobody would know the input, and a client that sends it again
   would have it typed twice. What did not get its turn is left to the next engine, as after a crash.
5. The answers and events that are durable go out, within one second. Today the queues are dropped when the
   stop begins (`CloseReason::ServerShutdown`), and a client asks again.
6. A last flush, if step 4 committed anything.
7. The connections close, in this order: the job's and its fence, the one that read for a greeting, the
   descriptor of the flusher, and last the engine's own, which then checkpoints and removes the log. If
   another one is still open the log stays, which costs the next start a short recovery and loses nothing.
   The stop closes them itself. Today that is left to the end of the runtime.

The flush of step 3 has no limit of its own. A disk that hangs keeps the engine until the service manager
kills it, which is the case below.

A process that is ended without that (`kill -9`, the end of a task on Windows, which is also how an
update and an uninstall stop the engine there) loses nothing: its commits are in the system's memory and
the next engine makes them durable first. Only a power cut before that can take them, and nobody was told
of them.

### The checkpoint job

The checkpoint job (`store_checkpoint.rs`) asks for one flush of the flusher, behind its fence, waits for
it, and then goes on by itself ("Nothing reads the log again" says why). The flusher never waits for the
job; what it has flushed is only told later while the job copies. The job's connection stays `FULL`, so it
flushes the log before it copies and the database file before the log may start again. The database file
never has a commit that the log could lose. A flush that began before the log started again is right as
well: the log starts again only when all of it is in the database file and that file is flushed. The job
does not make a mark durable by itself.

*What the fence costs.* One more flush for each job, off the lock. Commits made while the job runs are not
copied by it. The log can start again only when a commit finds all of it copied and nobody reading in it,
so that now needs a longer quiet moment: from the fence to the end of the copy, and not only during the
copy. Under steady commits on a slow disk the log therefore reaches 1000 pages more often, and more of the
work falls to the checkpoint inside a commit, which makes two flushes under the Core lock. The measurement
of pull request 3 reports how often the log started again and how many checkpoints ran inside a commit,
before and after. If the second number grows, the job can run once more as soon as it has ended: what came
after its fence is short by then.

**The flush of the log's header stays in the commit.** When the log starts again, SQLite writes a new
header and flushes it before the first frame, also with `NORMAL`. Without that flush a power cut could
leave the old header over new frames, and the recovery would put old pages into the database (SQLite's
ticket ff5be73dee). `synchronous=OFF` is therefore not an option. The job could take this flush over with
a small commit of its own right after its copy.

Measured on the Linux host, seven minutes, 7539 commits each, about eighteen a second:

| | The header is flushed by the engine's commit | By a commit of the job |
|---|---|---|
| Starts of the log (seen) | 30 | 30 |
| Of them, the engine's commit took over 10 ms | 13 | 8 |
| The longest of them | 391 ms | 104 ms |
| All other commits: over 10 ms, longest | 1, 35 ms | 0, 3.7 ms |

So the header is what is left of the disk in a commit, and it is rare: one commit in 250. The job takes
over part of it. The rest comes back as a wait for SQLite's write lock, which the job then holds for as
long as its flush takes. That wait has a limit of 5 s, after which the engine's commit fails, and today
it cannot fail that way. For five holds of over 10 ms in seven minutes that is a bad trade.

So **two flushes remain under the Core lock**: this one, once each time the log starts again, and those of
the checkpoint inside a commit, only when the job has not kept the log under 1000 pages (it starts at 250).
The line of a slow hold shows them, as `commitMs` and `checkpointMs`. Two things could still be done about
the header, and are to be weighed again together with step 2 of ADR 0147:

- a longer interval between checkpoints makes it rarer, for a longer log to read back after a crash;
- the job takes it over, with an answer to the wait for the write lock.

**What bounds the log.** The checkpoint inside a commit stays, for a job that fails or comes too late. It
does not bound the log while the job *runs*: it does nothing then, and the fence would stop it. So there
are two more rules.

- *A job that hangs while the flusher does not.* The job has 60 s from the moment it asks for its flush.
  (The longest stall seen in ten minutes on the Linux host was 6 s.) The flusher looks, since it is the
  thread that is known to move: while a job runs it does not sleep longer than a second. When the time is
  over and a flush of the flusher that began *after* it was good, the disk answers and the job does not.
  Then the storage has failed, with the kind `timeout`, and the engine ends with 74. That end leaves the
  mark like any other, so the next start pays for a look at the file. It is meant: a disk that lets one
  call hang is a reason to doubt the file. The time is not only
  for the length of the log: while the job copies, no answer to a change goes out. What the job had copied
  by then is safe, since all of it was flushed, and the next start recovers the log.
- *A disk that hangs for both.* The engine does not end for that (above). But the log may not grow without
  a bound: at 4000 pages (16 MiB) `wal_hook` does wait for the job, in the commit and under the Core lock,
  looks again, and checkpoints. This is the wait that every commit has today. It holds no lock that the
  job or the flusher needs, so both can end while it waits. A disk that is only slow gets its pause by it.

### The same flush

The call goes behind `soyeht_platform::fs`, with one public function on every system:

| | What SQLite calls today | What the flusher calls |
|---|---|---|
| macOS | `fsync`; `F_FULLFSYNC` only with `PRAGMA fullfsync`, which is off | `fsync`, called directly. Not Rust's `sync_all`, which is `F_FULLFSYNC` there |
| Linux | `fsync`: the bundled SQLite is built without `HAVE_FDATASYNC`, so its `fdatasync` is `fsync` | `fsync` |
| Windows | `FlushFileBuffers` | `FlushFileBuffers` |

Proof that nothing is weaker or stronger:

1. In SQLite 3.53.2 (`walFrames`) the only difference between `FULL` and `NORMAL` for a commit is one
   call: the flush of the log file after the last frame. (`FULL` can also fill a sector with copies of
   the last frame; not on a disk SQLite takes as safe for that, which is its default on all three
   systems.) The flusher makes that call on the same file, after the commit has returned.
2. A flush is of the file and not of a descriptor on macOS and Linux, and on Windows of the file's cached
   data, whichever handle wrote it. SQLite needs the same: its checkpoint flushes the log through its own
   handle, for frames that another connection wrote.
3. The flusher opens the log once, when the engine's connection has made it, and keeps it open. Linux
   reports a write that failed later once to each open descriptor, so a descriptor opened after the
   failure could miss it. The log is neither replaced nor removed while a connection is open.
4. It opens the log and never the database file or its `-shm`: closing any descriptor of those would drop
   the locks SQLite holds on them in this process. SQLite takes no lock on the log.
5. A test opens the store from a copy of the files as they were at the last flush, below.

`Store::open` still gives a connection with `FULL`, and the engine starts with it. Once `Core` is built,
one function of the store changes the connection to `NORMAL` and returns the flusher, so nobody can have
one without the other. The source rule allows `synchronous=` in three places: those two and the checkpoint.

On Linux `fdatasync` would do: SQLite's own comments say so, and it was about twice as fast in the same
run (3.9 against 8.6 ms in the median). It is left out so that this change moves a call and does not also
change it.

A flush asked for by a thread that holds the Core lock is refused, as a segment write is.

### Another connection that writes

The engine has one connection that writes, and this ADR adds none. A design that wants a second one, to
put a large text on the disk off the lock, should first look at the two ways that need none: a file of its
own, or a database file of its own with its own log. Either is flushed off the lock, and then a small
commit under the Core lock names it. The reason is SQLite's write lock. There is one for a database, and a
key that commits under the Core lock waits for whoever has it. The other writer holds it for as long as
its pages take to write, and when it is the one that starts the log again, for the flush of the header too
(391 ms at worst, above). After 5 s the key's commit fails. This is why the checkpoint job does not take
the header over (above).

If a second one is built all the same, these are its rules:

- It is opened by the store's one function, after the probe, with the checkpoint at close turned off.
  SQLite's own checkpoint after 1000 pages is on for each new connection, and is turned off too (`PRAGMA
  wal_autocheckpoint=0`). It never checkpoints. It closes before the engine's own.
- It holds no read open between two pieces. An open read bounds every checkpoint as the fence does, and
  the log could not start again for as long as the text takes.
- Its `synchronous=` is a fourth place where the word is written, so the source rule has to name it.
- It does not land before the switch to `NORMAL` and the fence. Until then the checkpoint job relies on
  every frame in the index being flushed, and a commit made without a flush breaks that.
- It looks at the state before it begins and before it commits, and a failed flush in its own commit (the
  header) sets it.
- Its commit has no mark. It is durable when a flush of the flusher *that began after it* was good.
  "Durable with the next commit under the Core lock" is true only today, with `FULL`: after the switch
  such a commit flushes nothing. So it is followed by a commit under the Core lock that names the text,
  and the answer waits for the mark of *that* one, like any answer. The flush for it covers the whole log,
  the text before it too. A text that no commit names was promised to nobody, and is removed at a start.
- Everything is ready before its transaction begins, and a transaction holds one piece of the text, at
  most 256 KiB. That keeps the write lock short. It does not bound it, since the file system can hold back
  a write.
- "Every hold is counted" does not see the wait: `hold_cost` charges it to the statement, as disk time. So
  it needs its own test: the write lock is held at a gate, a key is typed, and terminal output goes on. It
  fails while a commit under the Core lock waits for the write lock, which is the point.

### What an agent says is flushed off the lock first

The commit is not the only flush under the Core lock. What an agent's process says is written to the
segment files of its pane and flushed there, under the lock, for each read of the supervisor
(`append_agent_output`). ADR 0095 took the same work off the lock for terminals (#653) and left three
places: the two in `agents/recovery.rs`, and the one in `agents/switching/commit.rs` that writes what the
new harness said while a switch ran. They stayed because an agent's output is *decoded* from that log: the
checkpoint in the database (`acknowledged_offset`) was never to be ahead of what the disk has.

Measured before #653, in ten minutes of the session of "How it is proved" on the Linux host: one agent that
streams, one person who types, and beside it, on the same disk, the same engine with only the agent's flush
left out (its output is written and not flushed):

| | As it is | Without the agent's flush |
|---|---|---|
| Core lock held by segment files | 129 s | 21 s |
| Core lock held by commits | 176 s | 191 s |
| Holds of the lock, or waits for it, of 100 ms and more | 1289 | 515 |
| Two frames of output apart, p99, and over 100 ms | 218 ms, 675 | 121 ms, 319 |
| From key to echo, p99, and over 100 ms | 594 ms, 303 | 527 ms, 194 |
| `engine.status`, p99, and over 100 ms | 172 ms, 247 | 136 ms, 130 |
| A flush of 4 KiB on that disk, p99 | 575 ms | 561 ms |

So about 108 of the 129 s are the agent's, and the rest is the terminals', which #653 takes. The gain is
in the waits of 100 ms and more, which halve. The longest ones stay (11 gaps over 1 s in each run),
because the commits stay. Two equal builds beside each other differed by 10 % or less at p99, so of these
the output gap and `engine.status` say something, and the p99 from key to echo does not. The barrier takes
the commits away and leaves this one.

On a Mac each of these flushes should cost more: `sync_all` asks the drive to empty its cache there, which
SQLite's `fsync` does not. That is from reading the code. It was not measured.

So a pull request of its own comes before 2, with the mechanism of #653 and no second one:

- **The three appends go together** to `Screen::append_deferred`, and `terminal_writes` writes and flushes.
  A log has one writer at a time: a flushed append is refused while output waits, so one left behind would
  fail. `Screen::append_flushed` and `Screen::append_data_flushed` go away, with their rows in the table
  of `tests/blocking_io_rule/segments.rs`. The table is then empty, so either old call fails that rule.
- **The acknowledgement** to the supervisor says the lower of two positions: up to where the log is
  flushed, and the checkpoint. It is sent when a flush ends and when the checkpoint moves, whichever is
  later, from one function. An agent at rest is not polled, so the end of the flush must send it. The
  shared path of the terminals acknowledges all that is flushed, a record that is not decoded yet too, and
  is not used as it is.
- **The checkpoint may now be ahead of the log on the disk**, after a crash or a power cut. That is safe,
  since the supervisor was not told and sends the missing part again, at the same offsets: it goes into
  the log, and the decoder, which starts at the checkpoint, does not apply it twice. Two places take the
  opposite for granted and change: `decode_agent_log` reads from the checkpoint to the end of the log and
  would fail when that end comes first, and `poll_agent` subtracts the start of the process
  (`sequence_base`) from the end of the log. When the start is ahead of the log, the hole is recorded as a
  gap, as a terminal does. When the supervisor is gone as well, what the checkpoint covers is in the
  conversation, and only the raw bytes are missing from the log.
- **An agent whose output the disk does not take** is not read past the bound of ADR 0095 (`has_room`).
  Its program goes on, and the supervisor keeps the rest.

Proved without a clock, through `Hooks::before_segment_write` and a gate at the flush. Held: the agent's
message is shown and no acknowledgement goes out. Released: it goes out, also for an agent at rest. The
engine is killed while it is held: the supervisor sends that output again, and the conversation has it
once. The same with the kill after a switch and after a new process, where the start is ahead of the log.

*Order.* `agents/driver.rs`, where the acknowledgement is sent, is changed by this one and again by 2,
which makes it wait for the mark of the checkpoint's commit too. So 2 is built on top of this one. 1 does
not touch the place and may run beside it.

### Terminal output off the lock later (ADR 0147, step 2)

This does not take terminal output off the Core lock. A frame still waits for what a hold computes, for
reads of the database, and for the rare commit that the file system holds back although it flushes
nothing (0.04 % over 100 ms, 0.96 s at worst, in the table above).

Step 2 stays possible and needs none of this undone. Terminal frames carry no mark and pass the control
queue, so a hub that sends them without `Core` meets no barrier. The flusher belongs to the store. The
marks belong to `Core`, but whoever waits for one holds a handle and takes no lock. Whether step 2 is
needed is decided on the numbers of the next section.

## How it is proved

No test depends on a wait being long enough.

- **The gate.** `Hooks::before_disk_work("commit_flush")` runs in the flusher before each flush, so a
  test can close it. While it is closed: another pane prints, `engine.status` answers and gives the wait,
  and what a pane prints *after* a change arrives *before* the answer and the event of that change. A
  repeat of the request gets no answer, the process of a new pane is not started, and nothing is sent to
  an agent. When it opens, answers and events arrive in the order of their ids, and the repeat has the
  first one's answer.
- **The gate and a new connection.** With the gate closed, a client that connects gets its challenge and
  its welcome, its snapshot waits, and `engine.status` on that connection answers with the wait. A
  subscription to a pane that is being closed gets no refusal before the gate opens.
- **The gate and a connection that ends.** A request with a stored answer and an effect (a task that starts
  a process) is sent, its connection is closed, and the gate opens: the effect happens, once, and a repeat
  on a new connection gets the stored answer and starts nothing.
- **The gate and a long replay.** More than 8 MiB of durable events, one newer commit waiting: a client
  that reads gets the whole replay but the last event, on one connection. Many events that are not durable
  close it as `slow_consumer`, and the bytes that wait never pass 8 MiB.
- **Every hold is counted.** The tests that stop something the engine waits for (the supervisor, a usage
  source, a file, and from the third pull request the flush) read every hold of the Core lock made while
  it is stopped, and not only the slow ones the log names. None may last 500 ms *beside its own disk
  time*, so a loaded disk cannot fail the test, and a wait for anything else under the lock does. The
  ceiling is half of the shortest time the engine gives anything outside it (1 s).
  *The test names the hold it is there for*, by its purpose and, for a request, its method: for a stopped
  supervisor, the hold that takes the request which needs it, and a turn of the tick that began after the
  stop. It reads the numbers only after each hold it named has ended, and then once every other one that
  began has ended too. A hold that never comes fails the test by its name. When one is too long, the test
  prints its purpose, its method, and how long it was held, with the parts.
  *The hook needs more than it has.* `Hooks::lock_held` is called at the end of a hold with its purpose,
  method, time held and time waited. It also gets what `hold_cost` charged (statements, commits,
  checkpoints, segment files, the file port), and a second call, `lock_taken`, says that a hold began.
  Shown to fail with a wait of 1 s for the stopped supervisor put back under the lock, in the request and
  in the tick.
  *This replaces a signal the suite has lost.* The tests of `core_lock.rs` had a limit of 750 ms on a
  single answer, which a loaded disk could break. "Judge the engine's timing tests by order and not by a
  clock" (#636) asks for a number of answers before the stopped wait ends instead, and a single wait of
  about 1 s fits in that. Without this check nothing in the suite would report such a hold.
  *What it does not see:* a wait inside a statement's own rows, which `hold_cost` charges to the
  statement, and a flush left inside a commit, which counts as disk time. The second is held by the source
  rule: `synchronous=` may be written in three places, and one function sets `NORMAL`.
- **The failed flush.** A second hook makes the flusher's call fail. Nothing that waited is sent,
  `end_process` is called once with 74, and the next engine has what the disk had. In the engine's first
  minute the end comes when the minute is over (the test sets the clock), and until then a new connection
  is greeted and refused with the kind, and nothing is committed or sent to the supervisor. The same for
  each flush of the table "Every flush has a reader of its result".
- **Nothing reads the log after it.** A checkpoint job is held at `before_disk_work`, the flush of the
  flusher fails, and the job is released: it does not run, and the database file has the bytes it had. The
  same when the flush that fails is the one the job waits for behind its fence. A commit made after that
  flush and before the checkpoint runs is not in the database file when it has run, also when the fence
  found the whole log copied. A checkpoint inside a commit fails in a hold that commits again: it is tried
  once. One that meets a flush of the flusher waits for it, and does not run when that flush fails. A store
  that is closed after a failed flush leaves the log and the database file as they were.
- **No mark while the job copies.** The job is held in its checkpoint, a request makes a change, and the
  flusher flushes it well: the answer does not come. The job ends well: it comes. The job's flush fails: it
  never does, and the engine ends with 74. The same on macOS and Windows, where the rule is needed.
- **The job on an engine at rest.** Nothing commits, and the job runs to its end: the flusher makes the
  flush it asked for.
- **What bounds the log.** The job is held in its checkpoint and the flusher is free. When the test's clock
  has passed 60 s, the engine ends with 74, once. With the flusher held as well it does not end. Then
  commits go on until the log has 4000 pages, and the next one waits, under the Core lock (`lock_taken`
  says so and `lock_held` does not come). Both are released, the commit returns, and the log is copied.
- **The look and its answers.** An engine that ends with 74 leaves the mark. The next one listens before
  it looks: while the look is held, a client connects and gets `storage_unavailable`. A disk that fails
  during it gives the same, and the look is made again. With damage every request gets `storage_damaged`,
  and after the choice the same process goes on and closes the connections made before. (What the look and
  the choices do is proved in 2a.)
- **A device in the first minute.** Its `hello` gets the kind and never `unauthorized`, with the devices'
  table emptied under the engine, so that a read would show.
- **The stop.** The flush of the stop fails: no confirmation reaches the supervisor, and the exit status is
  74. It succeeds: the confirmation comes after it, and a client reads the answer that waited.
- **The power cut.** The gate is closed after some commits. The test copies the log as it was at the last
  flush (a hook of the test sees each flush) with the database file, and opens a store on the copy. No
  checkpoint runs in between; how a checkpoint survives a power cut is SQLite's and does not change. It
  has every commit whose mark was durable. No answer, event or effect that the test recorded belongs to a
  commit that the copy does not have. The copy is also made with the later frames cut in the middle.
- **The refusing engine**, on a data folder in which the database cannot be written: it stays up, answers
  the `hello` of a client on this computer, gives the kind in `engine.status`, and refuses the rest, the
  `hello` of a paired device with the kind and not as `unauthorized`. When it can write it goes on by
  itself: a pane that printed more than 8 MiB meanwhile has its last 8 MiB and a recorded gap, and the
  shell in it is the same process. A second case has a database that cannot be read: the first message is
  the refusal, with the kind, and no `auth.challenge` comes. `soyeht-mcp` answers a tool call with the
  error, and the call after the recovery works.
- **The probe**, through `Hooks`: it fails N times and then passes. The threads of the process and the
  connections the supervisor saw are the same after N failures as after none, the generation has grown by
  one, and `engine.ready` was printed once.
- **The log written over itself**: every byte of a log longer than one piece is written and flushed before
  SQLite opens the database (a hook of the test sees the order), and the log is the same after it. A link
  in place of the log is refused, and what it points to is not touched. A missing log is no failure.
  Between two tries of the probe no connection is open. A migration that fails N times leaves one backup.
- **The refusal as a greeting**, in a vector file that every client is to pass: which first messages are
  an engine without its storage, with the kind, and which are not.
- **A failed commit changes nothing in memory**, for each method that changes something, as above.
- **What raises the mark:** a commit in a transaction and one outside it do. A failed commit and a hold
  that only read do not.
- **The rule test**, as above. Each new test is shown to fail on the code without the part it tests.

**What catches a regression later is the tests above, in the gate.** The measurement below asserts nothing.
It answers one question once: what do people wait for before and after.

**Measured before and after**, main and the branch at the same time on the same disk, ten minutes
(`tests/stall_session.rs` and `scripts/compare_stalls.sh`, which come with pull request 1): 20 shells of
which one prints every 20 ms, an agent stand-in that streams, a person who types a letter at a time and a
new line now and then. It compares the longest and the p99 gap in the output, key to echo, and `engine.status` on another
connection; the holds of 100 ms and more and the waits for one, how many and the longest (the lines of
single holds *and* the counts of the summary each minute, since the log names only the first of a run and
one twice as long); the time from commit to durable; the number of flushes; the answers that waited for a
checkpoint of the job, how many and the longest; the times the log started again; and the checkpoints that
ran inside a commit.

*The load is measured, not made.* In each run a thread writes 4 KiB to a file on the same disk and flushes
it, four times a second, and its times are printed beside the others. A run on a quiet disk proves
nothing: one counts when that p99 is 50 ms or more. On the Linux host the load is its ordinary work, the
builds of others. On a Mac it is a build of the workspace on the same disk.

## Which pull request brings what

| | Brings |
|---|---|
| 1. The marks, engine | Frames and answers carry their mark, still with `FULL`, where a commit is durable when it returns: a test asserts that every frame is durable when it is queued, so none waits and each leaves when it does today. The test that a failed commit changes nothing in memory. The handlers it finds are corrected, which *is* a change of behaviour, for a commit that fails. The check that counts every hold and gives a single one a ceiling, in the tests of `core_lock.rs`. `tests/stall_session.rs` and `scripts/compare_stalls.sh`, so that main has them when 3 is compared with it |
| 1a. What an agent says, engine | The three segment writes under the lock go off it, and the acknowledgement follows the flush ("What an agent says is flushed off the lock first"). After #653, before 2; not a part of the barrier |
| 2. The effects, engine | Jobs, the work of requests and push alerts wait for the mark of their hold, still with `FULL`, and so start at the end of it. New behaviour: the work of a request outlives its connection, the order of a stop, a connection that reads on, the queue of the short list. The rule test, and the handlers that change a file after their commit |
| 2a. A damaged database, engine and command line | ADR 0228: the mark, the look, the three choices and the command for them. Needs none of the others and may run beside them |
| 3. The switch, engine | `NORMAL` with the flusher, the fence, the results of every flush, what bounds the log, the probe and the refusing engine, what it adds to 2a (the mark of an end with 74, the answers while the engine looks or waits), the log written out at both ends of the process, the gate and power-cut tests, contracts 07 and 08, which describe the engine of today until then. In `protocol.json`: the two fields, the two errors and the words, so the generated Swift, TypeScript and Rust change too, and the Mac, iPhone, desktop and Android builds must pass. The Rust side of the greeting (`soyeht_protocol::handshake`, which the desktop, Android, the command line and `soyeht-mcp` use) and the **new** `contracts/vectors/greeting-refusal.json`, which it passes. It lands with the measurement |
| 4. The clients | The Swift handshake passes `greeting-refusal.json`. The Mac, the iPhone and the desktop show the words. The Mac and the desktop offer the three choices of 2a. The three kinds, with a reason of their own that is retried, in `contracts/vectors/paired-route.json` |
| 5. Android | The words, in its own screens. Its connection is the desktop's client |

**A vector comes with the code that passes it.** `paired-route.json` is passed by the Mac and by the
desktop, and a case more fails both until they have it, so 3 leaves that file alone and 4 changes it.
`greeting-refusal.json` is new and only the Rust handshake reads it in 3.

**Between 3 and 4** the clients of today meet a refusing engine like this. When the database can be read,
`hello` passes on the same computer, `state.snapshot` is refused, and the client ends the connection, says
that it failed and tries again with its backoff, for as long as it lasts. A paired device has its `hello`
refused with a kind it does not know, which it takes as a connection that ended, and it does the same.
When the database cannot be read, the client calls the first message a failed connection and does the
same. Nothing is forgotten in any of these cases. That is worse words than after 4, and better than today,
when no engine is there at all.

## Rejected

- **`NORMAL` alone.** A client could hold an event id that the database loses and gives to another event.
- **`FULL` for some writes only.** They would still flush under the lock, and the promise would depend on
  a list being right.
- **One commit for each tick.** Fewer flushes, each as long.
- **A thread that owns the connection.** Handlers read what they have just written; about 86 files
  change.
- **An own SQLite file layer that keeps the log in memory.** Then no commit touches the disk, but it is
  unsafe code under all the data, and another program that opens the database meanwhile could read a
  broken log.
- **An engine that goes on after a failed flush and refuses changes.** Its memory has changes that the
  disk may not have, so its reads would be wrong as well.

## Consequences

- An answer to a change takes what it takes today, a commit and a flush, but nobody else waits for it.
  Many changes at the same time are faster, since they share a flush.
- A read that comes right after a change, of anybody, waits for the flush of that change. On the Linux
  host a commit was durable after 5 ms in the median and 40 ms at p95, at a light rate.
- An answer to a change made while the checkpoint job copies waits for the end of the copy. Terminal output
  does not.
- The wire gains two fields of `engine.status` (`db.flushWaitingMs`, `db.unavailable`) and two error codes
  (`storage_unavailable`, `storage_damaged`), the next free ones when 3 is pushed. An older client ignores
  the fields and shows the sentence of the error.
- The work of a request goes on after its client has gone. Today it was cut off, and its last step never
  ran.
- A failed flush of any kind ends the engine, that of the checkpoint inside a commit too, which today
  nobody hears of.
- ADR 0079 gets: a commit is made under the lock and flushed off it. ADR 0004 and contract 07 say
  `NORMAL` and the barrier where they say `FULL`. ADR 0159 names a second place the engine ends itself
  from.
- Contract 07 promises a notice in the inbox when the disk is full. It was never built, and it cannot
  be: a notice is itself a stored row. The typed error, the field of `engine.status` and the words of the
  clients take its place.
