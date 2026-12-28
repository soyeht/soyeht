# Contract 07 · Persistence and surviving restarts

Status: SETTLED on 2026-09-10 (Caio's decisions at the end). Evidence of today's
behavior: memory `reference_soyeht_persistence_today_2026_09_09`; comparison
with internal analysis. Rule: preserve today's model
(launchd + engine + ptyd + segments) and fix its weak points.

## 1. Three processes, three lifetimes
| Process | Supervisor | Dies when | Holds |
|---|---|---|---|
| App (Mac/Linux/Windows/iPhone) | user | window closes | nothing durable |
| Engine | launchd, KeepAlive | update, crash | state (database), ACP as CLIENT, board, loop, lead agent |
| `ptyd` (process supervisor) | launchd, KeepAlive, separate | only machine restart or explicit `stop` | ALL pane processes: shells, harnesses in raw terminals, ACP harnesses and language servers |

**Decision A (Caio):** `ptyd` also holds agent harnesses (ACP).
For PTY it provides a pseudoterminal; for ACP and LSP it provides stdin/stdout pipes.
The engine speaks to the ACP harness through `ptyd` (local socket), never
as a direct child process. Updating the engine = engine restarts, reconnects
to `ptyd`, and the harness continues its turn without noticing.
Updating `ptyd` = rare; requires a “will stop agents” warning and all panes
idle, or descriptor handoff (outside v1).

## 2. One owner, one database
- **Owner of all durable state: the engine.** Apps never write durable files
  (end of Swift writing `workspaces.json`).
- **One SQLite database** (`soyeht.db`), with `user_version` and numbered
  migrations, WAL enabled, engine-only writes. Tables: workspaces,
  panes, ACP sessions (native ID, cwd, harness, version), ACP transcript
  (messages), the messages that wait for the harness of a terminal pane
  (`terminal_messages`: each with its state, kept for `terminalMessageTtlSec` after it ended),
  the requests of a harness (`agent_requests`: an answered one is kept for a day, and for as long
  as an answer of its pane waits to be sent),
  tasks, subitems, comments, attempts, loops, paired devices,
  events (append-only log with increasing IDs for reconnection and iPhone).
- CBOR only where an append-only signed log already exists (`owner_events`);
  everything else moves to the database. `ptyd` stores its process registry
  in its own file (currently RAM-only: fix it) for reconnection after engine restart.
- Screen (PTY segments): as today, 512 KiB per segment, 32 MiB per pane,
  replay by offset; **one** format (retire the legacy flat log). Recording
  enabled by default, capped, with a “do not record this pane's screen” button (secrets).

## 3. What returns after each event
| Event | Raw terminal | Agent pane (ACP) | Board/tasks | iPhone |
|---|---|---|---|---|
| close app | everything continues (engine + ptyd alive) | same | same | same |
| engine update/crash | process lives in ptyd; screen replay; nothing lost | harness lives in ptyd; engine reconnects and resumes the ACP stream in place; nothing lost | database | reconnects and requests full state |
| ptyd restart (rare) | process dies; a new shell returns in cwd + recorded screen; agent relaunched by native ID (per-harness resume command table in internal analysis) | harness dies; `session/resume`; if unavailable, contract 01 | database | same |
| Mac restart | same as above, for everything | same | database | same |

Rules drawn from others' issues: never delete a native session ID because of
time; do not resume a pane deliberately closed by the user; never leave an
old `ptyd` generation running invisibly (only one, adopted by the new engine,
with a protocol version on the socket).

## 4. Caio's decisions (2026-09-10)
1. ACP harness under `ptyd`: **A**.
2. Database: **one SQLite database**, “if that is the best idea” — it is:
   8 of the 10 apps use it, with migrations.
3. Recorded screen: enabled by default, capped, with an off button
   (assumed, not contested).

## 5. History that is damaged

A power cut, a failing disk or another program can leave a pane's history files such that they cannot be
read in full. **The engine always starts**, and the damage costs what cannot be read and nothing else: no other
pane, and not the same pane's newer files.

**What is restored.** The files of a pane are read in the order of their numbers.
- A damaged file gives its whole records up to the damage. What comes after the damage in that file is not used.
- **The files after it are kept.** What is missing between the last record before the damage and the first record of
  the next file is a declared gap, shown as any other missing section (contract 08 section 6). The offsets in
  every record say exactly how much is missing, so no order is guessed. A file that already ended in a gap gets one longer gap. The same holds for a file that is
  shorter than it was but ends at a record, or that is not there.
- A file is unusable for its order in one case: it starts before the end of what the files before it hold. It would
  tell the same output twice, so it is set aside whole.
- With no file after the damage, the history ends there. How much was lost is not known, and is not guessed.
  A terminal whose process is still alive gets from `ptyd` what `ptyd` still holds, after a gap for the rest; the output of an agent goes on
  at the offset up to which the engine had decoded it, after a gap.
- A record at the end of the newest file that was never written in full, or a newest file shorter than its header, is what an
  engine that was killed leaves, not damage: it was never acknowledged, and is cut off (ADR 0004).
  Known limit: a damaged length in one of the last records of the newest file cannot be told from it, and is cut off too (at most 64 KiB).

**What is set aside.** A damaged file is never deleted by the engine at that moment and never written to. It stays in the
pane's folder as `<its name>.damaged-<n>`, and a clean copy of its whole records, with the gap, takes its place; new
output goes to clean files only. It is not read again. A pane keeps the last **4**; one more replaces the oldest. They are removed when
the pane closes (its history files are not: they stay in the data folder, as before) and with the data folder.

**Whatever else is wrong with a file** (it may not be opened, it is of zero length, its header is damaged, a folder or a link is in its place)
is treated the same way. A file that may be read and not written is copied whole. A file in the place of the pane's folder
is set aside inside the new folder.

**When the files cannot be put right.** The clean copy cannot be made (a full or read-only disk), the disk fails to read a
file for a reason that says nothing of the file (it is busy, it gives a passing error), or the folder cannot be used at
all. The pane then shows what can be read, its new output is kept in memory only, as for a pane that is not recorded, and
the next start tries again.
- A file is replaced only once its clean copy is whole and flushed, and each on its own: with several damaged files, those before
  the copy that failed are put right already, and the others are as they were.
- After a failed read no file is changed at all, so a healthy file is never set aside for a passing error.
- A copy that was not finished (`<its name>.clean`) goes at the next start, or when the pane closes. One whose file is not
  there was whole (the engine ended between the two moves, on a file system with no hard links) and takes the place at the
  next start.

**What is logged.** One line for each pane with damage at each start that finds it: `engine.pane_history_damaged` with the kind
of the first damage, the number of files that could not be read in full, whether the pane's output is recorded and, when the
files could not be put right, the kind of what refused it; or `engine.pane_history_unavailable` when the folder cannot be
used. Never a message text or a path. A start after the repair finds nothing and logs nothing.

## Review applied (2026-09-10, findings R04, R09, R24)

**Engine ↔ ptyd channel (R04).** Its own local socket, with a protocol version. For each process, `ptyd` stores: `instanceId`, `instanceKey` (spawn idempotency key supplied by the engine), `generation`, type (pty | pipes-ACP | pipes-LSP), cwd, argv, filtered env, and an **8 MiB retention buffer per process** (terminal bytes, ACP messages or LSP frames) with sequence numbers. Retention owner: `ptyd`, only until `ack`. Owner of durable segments (recorded screen, 512 KiB × 32 MiB per pane (sic)): the engine, which writes and flushes them before sending `ack {seq}`. The engine shows output before it is written: what waits for the disk is kept in its memory, at most the live window of the pane (2 MiB), and past that it stops reading the process until the disk has caught up; an engine that dies reads it again from `ptyd` (ADR 0095). If retention fills without `ack` (engine absent too long), `ptyd` does NOT block the child process: it discards the oldest bytes and records a `gap {fromSeq, toSeq}` marker; on reconnecting, the engine turns that marker into a segment gap record and the client sees “missing section” (contract 08 §6). Declared loss, never silent. Spawn is idempotent by `instanceKey` (a second request with the same key returns the same process); `close {instanceId}` is idempotent (closing an already closed process returns ok and never relaunches it). `ptyd` also closes several processes in one request, `close_many {instanceIds}` (at most 256; the supervisor lists the `close-many` feature in its welcome, ADR 0171): the registry is written once, every process is killed and collected before the answer, and the engine falls back to one `close` each for a supervisor that does not list the feature. The engine records “spawn requested {instanceKey}” BEFORE calling `ptyd` and reconciles on reconnection: a process with that key exists → adopt; no process → repeat the request. On reconnecting, the engine presents `engineGeneration` (increasing, persisted in the database); `ptyd` accepts ONE engine at a time and **refuses a generation lower than the last accepted** (`stale_engine_generation`), so an old engine cannot evict the current one. There is no upper bound on a higher one: the engine takes its number at each start, before it reaches `ptyd`, so a crash loop can leave any distance (ADR 0160). On Mac and Linux a connection first proves that it can read the supervisor's secret file (contract 08 §2.6). `ptyd` replays everything since the last `ack` and the list of unanswered ACP harness requests; LSP request correlation belongs to the engine. `ptyd` registry in a file (not only RAM). Incompatible version: the engine reports `ptyd_unavailable` and does NOT open another `ptyd`; never two live `ptyd` generations.

**The size of a terminal (ADR 0224).** `resize {instanceId, cols, rows, read_through}` answers `resized {end_seq}`: the output position of the process when the size took effect, read while no output is taken in, so what is before it was written at the old size. `read_through` is the position the engine has read to; `ptyd` reads only that the field is there, and the position is what the engine falls back on. A supervisor from before this answer ignores the field and answers `ok`, and the engine then takes the position it sent; an engine that does not send the field gets `ok`. The record is part of the pane's output log, and `soyeht_store::segments` writes and reads it: the file `sizes` beside the segments, owner-only, one line `offset cols rows` for each size. A line is added in the write that has the first byte of that size, off the Core lock and after the bytes, so a size at which nothing was written (a window edge being dragged) leaves none; the lines of a segment are dropped in the write that drops the segment. A size the engine is told of after its output was written gets a write of its own. As a record of the output it is not flushed where it is written, and it is never waited for. A power loss can take the newest lines while their output stays: that output is then of the size before them. A last line that is cut short or says a size no pane has ends what is read, and a file that is missing, empty, not readable or too long is history of no known size: it stops no pane from opening. The file is written anew when it has four lines for each size that is kept, so it stays short in a pane that is resized all day. It has the life of the segments, which stay until the data directory goes (`soyeht uninstall --delete-data`). At most `limits.terminalSizes` of them are read back.

**The environment of a process.** `ptyd` starts every process with an empty environment and adds names from fixed lists, never everything it has: its own environment, and the user's service manager's, hold what is not a pane's. (1) Every process: the person's identity, `PATH`, language, temporary folder and shell, on Linux the XDG folders of the person (`XDG_CONFIG_HOME`, `XDG_DATA_HOME`, `XDG_STATE_HOME`, `XDG_CACHE_HOME`), on Windows the folders of the system and the account. (2) What the engine asks for in the spawn, each name checked against what that type of process may be given; any other name refuses the spawn. (3) A terminal only: the variables of the person's login session, so that a program behaves as in any other terminal (the session's bus and runtime folder, the screen, the key agent; on macOS the key agent; on Windows every variable of the person's account, `PATH` included and `SOYEHT_` ones left out, read from the registry when the terminal starts, since no shell there brings them). A terminal an agent asks for (a command it runs, a delegated or background agent's too, or its sign-in) is a terminal and gets them all; the adapter that drives the agent and a language server, started on pipes, get none. On Linux their values are read when the terminal starts, from the systemd user manager, else from `ptyd`'s own environment. The lists, the sources and the reasons are in ADR 0210. No variable of Soyeht's own is passed except the pane's binding (contract 08), which the engine gives to that pane alone.

**An input meant for one program (ADR 0205).** `guarded_input` is `input` with `expected_pid`, the `pid` of a program the supervisor named in a `Foreground` answer. Immediately before the write `ptyd` checks that this process still has the terminal: on Mac and Linux that it leads the terminal's foreground process group and is neither ended nor suspended, on Windows that it runs in the job of the pane's process (whether it is the one reading the console is not known there). It proves which process group has the terminal, not which process reads it: a program the harness starts in its own group passes, and the screen covers that (ADR 0165, rule 4). When it does not, or `ptyd` cannot tell, **nothing is written**, no receipt is kept and the answer is the error kind `foreground_changed`; a process with no terminal answers `wrong_process_kind`, and an empty input `invalid_params`. Each `guarded_input` is checked on its own and `accepted` says how many of its bytes the terminal took, so an engine that sends a paste in parts knows where a refusal cut it; `ptyd` neither adds nor finishes a paste marker, and closing a paste that was cut is the engine's (ADR 0205). `ptyd` lists the `guarded-input` feature in its welcome. An engine sends the request only to a supervisor that lists it, and otherwise does not type: it never sends the same bytes as an `input`. A supervisor that does not know the request ends the connection and writes nothing. The check narrows the race with a program that ends and cannot close it: ADR 0205 says what a shell does with bytes that arrive in what is left of it.

**Reconcile before returning tasks (R09).** After restarting, the engine first asks `ptyd` which processes are alive; it returns tasks only from panes whose process no longer exists. Partial dispatch (task reserved, worktree created, pane not opened) is resumed or undone using the recorded steps.

**Durability (R24).** Data is acknowledged to the client only after a SQLite WAL commit with **`synchronous=FULL`** (synchronizes on commit; `NORMAL` may lose acknowledged commits on power loss), with periodic checkpoints. Declared limit: the guarantee is that of Mac storage (SSD with honest caching). On a Mac `synchronous=FULL` promises less than that after a power cut: SQLite flushes with a plain `fsync` there, which hands the data to the drive but does not make the drive empty its own cache, and the engine does not turn `PRAGMA fullfsync` on. What the drive still held can then be lost; the end of the engine, or of the system without a power cut, loses nothing. Full disk: durable mutations are refused with `disk_full` and an attention-inbox notice; live processes are not killed. Separate configurable retention for: screen (segments), ACP transcript, tasks/history (unlimited), experiment dataset (contract 05). “Do not record this pane's screen” disables both segments AND that pane's dataset. Migration: automatic database backup before migrating, in `backups/` of the data directory as `before-v<schema>-<uuid>.db`, where `<schema>` is the one migrated to. The copy is written under a temporary name, made private and flushed, and renamed to its final name only when whole; a failed copy is removed, and a leftover from a killed start is removed before the next migration copies. After a start that opened the database the engine keeps the two newest backups (the highest schema, then the time of the file) and removes the older ones in the background; a backup of a schema newer than the engine is left alone, it touches no other file of that folder, and one it could not remove is logged and tried again at the next start; an engine older than the database refuses startup with a clear message (no silent downgrade). While holding `engine.lock`, an engine that refuses startup for a newer schema writes a private `data-is-newer` note in the data directory so a waiting desktop window can report the reason at once, and an engine that opens the database removes it.
