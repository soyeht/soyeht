# ADR 0228: A damaged database waits for the person's choice

- Status: accepted, not built yet
- Date: 2026-12-24
- Pull request 2a of ADR 0227. It needs none of the others. It adds to contract 07 what is decided here.

## Context

SQLite finds damage in `soyeht.db` only when a statement reads the broken page. Then that statement fails
with `SQLITE_CORRUPT` (or `SQLITE_NOTADB`, when the first page is not one of a database).

- *While the engine runs*, the request is refused as `internal_error`, the engine goes on, and nothing
  remembers it. The next start does not look either.
- *When the start itself meets it*, the engine ends with status 1 and the service starts it again each
  second, for ever. Nothing tells the person what is kept or how to go on.

A flush that fails (`SQLITE_IOERR_FSYNC`) is the other sign that the file may not hold what SQLite thinks.
Today it refuses a request, or is dropped when a checkpoint meets it, and nothing looks at the file later.

## Decision

An engine that has a reason to doubt its database looks at the whole file at its next start, before
anything else reads or changes it. When the file is damaged it changes nothing on its own. It waits, and
the person chooses how to go on.

### The mark

`storage-failed` is a small file beside the database that only its owner can write. It is there from the
first sign of doubt until a look was clean or the person has chosen. It holds the reason, the time, and
later what the look found.

What leaves it in this pull request is not an end of the engine, since none of today's ends has to do with
the storage (70 is the poisoned lock, 1 a start that failed). It is an *error of SQLite in a running
engine*: `SQLITE_CORRUPT`, `SQLITE_NOTADB` or `SQLITE_IOERR_FSYNC`, from any statement, commit or
checkpoint. The one place in the store that turns an SQL error into its own (`From<rusqlite::Error>`)
notes it, and the checkpoints, which today drop theirs, note it there too. A job writes the file off the
Core lock, once for each engine. The engine then goes on as it does today: the request is refused, and
nothing else changes until the next start.

So the look has a cause of its own before the switch to `NORMAL`, and its tests need nothing of that pull
request. The switch adds one more cause: an engine that ends itself with status 74.

### The look

A start that finds the mark looks before it does anything else with the database, and so *before* a
migration and the backup that a migration makes. The connection is one of its own that never writes, with
SQLite's checkpoint at its close turned off (`SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE`), so that the look does not
copy a log into a damaged file. It runs `PRAGMA quick_check`, which finds a broken page or tree, and not a
page that is old but whole.

- *Clean:* the start goes on, and the mark goes away when the store is open and its first commit is made.
- *The disk fails during the look:* the start fails as any start does today when the database cannot be
  opened (status 1, and the service starts it again), and the mark stays.
- *Damage:* the kind is `storage_damaged`, in the log, in the mark and in what the command says. The result
  is kept for the life of the process, so the look runs once.

A start without a mark that meets `SQLITE_CORRUPT` or `SQLITE_NOTADB` while it opens or migrates the store
has found damage as well, and does the same.

*What it costs.* `quick_check` reads the file page by page, in the order of the trees and not of the file.
From a disk that is slow, so slow that the engine would seem dead. So the look reads the file once from
front to back, in pieces of 1 MiB, before it asks SQLite, which then finds the pages in the system's
memory. Measured with a database of 1.08 GB whose index was filled in no order, as that of the stored
requests is. On the Linux host, under its normal load, the system was told to forget the file before each
run:

| | The look |
|---|---|
| Mac, from memory | 1.4 s, of which 0.9 s is the processor |
| Linux, NVMe, `quick_check` alone | 234 s and 275 s |
| Linux, NVMe, read front to back first | 3.2 s, 34.5 s and 46.2 s |
| Linux, hard disk, read front to back first | 12.4 s and 12.6 s |

Reading the file took 2 to 4 s of the third line. In its two slow runs the system had dropped about a
quarter of the pages again before SQLite asked for them. (The full `integrity_check` took 5 to 6 s on the
Mac, from memory.) There is no limit on the time, since a look that is cut off says nothing. The log has a
line at its start and one at its end, with the time. A stop interrupts it, and the mark stays. It delays
only a start that finds a mark. Until the pull request of the switch a window says during it that the
engine is not running.

### After damage

The engine stays up. It holds the lock of its data folder (`lock_singleton`), so no other engine can open
the file, and the service has no reason to start another. In this pull request it does not listen: it has
no way yet to say to a client what is wrong. A window says that the engine is not running, as it does
today, and an engine that a window starts ends at the lock.

That alone would be worse than today for a database with an old and harmless fault, which still opened. So
the way out is said wherever a person looks without a window. `soyeht` without arguments and `soyeht
status`, when no engine answers, read the mark and say that the engine waits for a choice, with the
command that makes it. The last line of the engine's log before it waits names the command too. The pull
request of the switch follows closely: with it the engine answers during the look and after it, with the
kind on the wire. The clients' screen comes after that.

Nothing is moved, restored or started empty by the engine on its own, however long it waits.

*What is kept in any case:*

- the programs of the terminals, in the supervisor, with the last 8 MiB of the output of each. (No agent
  process is kept after a restore or a new start, below);
- the recorded output, which is in files of its own, and the files of the projects;
- the damaged database with its log, which is moved aside at most and never deleted;
- the backups that migrations made (`backups/`). The last of them is from before the last version that
  changed the database, so it can be weeks old, and a profile that never saw such a version has none.

### The three choices

| The choice | What happens | What it costs |
|---|---|---|
| Go on with the file as it is | the mark goes away and the start goes on. It is right for a fault that is old and harmless, which nobody looked for before. The next sign of doubt makes a new mark, and the start after it asks again. Not offered when the store cannot even be opened | what is broken may fail later, at the request that meets it |
| Restore the last backup | the damaged files are moved aside, a *copy* of the backup takes their place, and the start migrates it as usual | what was stored since that backup, and every access that was given: each device pairs again, and trust and permissions are asked for again. What was under way on that day ends, and so does the turn of every agent that runs now |
| Start new | the damaged files are moved aside, and the start makes an empty database | everything the database held, and the turn of every agent that runs now. The engine has a new id, so each device pairs again |

- *Who offers it.* The command line, `soyeht`, on the computer of the engine: a command that reads the
  mark, says what was found, the date of the backup and what each choice costs, and asks for a clear yes.
  A screen for it in the Mac and the desktop comes with the pull request of the clients and runs that
  command. A phone can only say that the choice is made at the computer.
- *How the choice reaches the engine.* As a small file in the data folder that only its owner can write,
  and not as a request: when the database cannot be read the engine does not know its own id, so there is
  no greeting and no `hello`. The engine that waits looks for the file once a second. It has no connection
  open, so nobody moves a file under a program that uses it. The command does not touch the database
  itself.
- *A crash in the middle.* The file of the choice names the folder the damaged files go to. The database,
  its log and its index go there together. Each step is done if it is not done yet, the folders are
  flushed, and the file of the choice goes away last, after the mark. So the next start ends what this one
  began.
- *The backup is looked at first.* It is copied and checked in the same way before the damaged files are
  moved. When it is damaged too, or there is no room for the copy, nothing has moved, the command says so,
  and the choice is open again.
- *Which backup is the last.* Their names are `before-v<schema>-<uuid>.db`, with the schema the migration
  went to and no time. The last is the one with the highest schema. Of two with the same (a migration that
  was tried twice, or one that ran on a restored copy) it is the one with the newest content: the time of
  the newest event inside it, which the engine reads and writes into the mark before it waits. The time of
  the file is only used for a backup that cannot be read, since a copy of the folder or a restore from the
  system's own backup changes it. The command shows schema and time of both, and the person can name
  either.
- *Two backups are kept.* A start that opened the database keeps the two newest and removes the older ones
  (#717, contract 07). A start that waits for a choice, or that did not finish, removes none. Of two with
  the same schema that rule goes by the time of the file, not by the content as the choice above does. The
  two orders can differ, after a migration that ran on a restored copy or when something else changed the
  times. That matters once there are three of one schema, and the pull request that builds the restore
  makes them one order.
- *A restore gives back no access.* A device that was revoked after the backup would be paired again in
  it. So the restore keeps the person's work and resets everything that grants access. By name:
  - the devices: `devices`, `device_nodes`, `device_notice_marks`, `pairing_tailnet`, `pair_windows`,
    `pair_requests` and `push_registrations`;
  - `project_trust`, `web_session_grants` and `web_permission_requests`;
  - `adapter_acknowledgements`, the packages a person let run unchecked;
  - in `agent_runtime`: the "always" answers of each pane (`permission_rules`), its permission mode (`mode`
    and the same key of `requested_options`, which go back to the harness's default) and the tokens its
    process proves itself with (made anew). A ceiling on the mode stays, since it only takes away;
  - the settings `harness.defaultMode.<harnessId>`, and the permission mode in the executor of a task.

  `harness_sign_in` stays: it holds only which way to sign in the person chose, and no credential.

  No setting in the database opens the engine to the network. That is an argument of the service, and a
  restore does not touch it. The command says all this in the words it asks a yes for.
- *A restore takes up no old work.* The rule: everything a start would carry on by itself is ended as
  interrupted, and what it said stays readable. This is what a start and its tick do with each, read in the
  code of today:

  | In the backup | What a start does with it | After a restore |
  |---|---|---|
  | `agent_prompt_queue`, `carried`, a running turn | sends the queue; ends the turn if the process is gone | the queue and the turn end as interrupted |
  | `agent_outbox` | sends it to the process, if that still runs | removed, with the process (below) |
  | `agent_requests` without an answer | ends them if the process is gone, and else shows them again | end as decided by the system, and nothing is sent |
  | a pending harness switch | ends it by itself and goes back to the first harness | the same, no rule needed |
  | `task_dispatch` before its last stage | makes the worktree, starts the pane, sends the prompt | ends |
  | `task_block_retries` | queues "Retry the task" for the agent | removed. The task stays blocked, with its reason |
  | `task_reviews` that are not resolved | starts the reviewer, or reads what it found | end without a result |
  | a task with a pull request (`task_feedback`) | sends its agent what failed there | the task has no agent any more (below), so nothing is sent |
  | `task_loops` | runs the next round | off |
  | `moves` | below | below |
  | a build of an avatar (in `avatars`) | ends one that ran (`interrupt_builds`) | the same, no rule needed |
  | an experiment capture that is on | goes on recording | off |
  | `input_intents` | only compares receipts. The text of an input is not in the database, so nothing is typed | removed |

  A task that an agent had goes back to `todo` with no owner. Its attempt ends as `returned`, with the
  restore as the summary, and so do the dispatch and the retries that hang on it. One in `in_review`
  stays there, without an owner.

  *Moves.* A start gives a commit back to `prepared`, cancels a move that was being materialized, packs
  one that was being prepared and, by their age, ends those that wait. Ending a move on the target closes
  the pane and removes its worktree. Weeks later that move may long be done here, with work in that
  worktree. So a restore ends the open rows itself: on the target as `cancelled`, on the source before the
  commit as `released`, both with the reason `interrupted`. It closes no pane and *removes nothing of the
  person's work*: the worktree stays. Later sweeps still remove the transfer folder of an ended move and
  the staging folder of its clone (`.soyeht-clone-<id>`), which hold only copies. A source that had
  committed stays as it is: its pane is held until the person releases it, and no start carries that on.
  If a move was really in flight, the other computer shows it as waiting. A target ends it by itself when
  it is old enough. A source does not: the person cancels it there, or, once it has committed and its
  lease is over, releases it by force. A pane that was moved away after the backup is here again as it
  was. The session on the other computer goes on there, and the two are separate from then on.

  *Agents.* No agent process outlives a restore or a new start. What the engine knows of one is where its
  output and its requests stood on the day of the backup, or nothing at all, so it could not go on with
  it: its questions would reach nobody, it would keep the permission mode it was started with, and beside
  the pane's new process it would write the same files and the same session. So every process that the
  engine started as an agent ends, with the commands it runs, whether the chosen database knows its pane,
  its process, both or neither. How that is done is under "The programs" below. The conversation is not
  lost: the harness keeps its own record of the session, and a pane the database has starts a new process
  on it, as after a restart of the computer. It is given nothing to do.

  *A draft in the editor* is the person's work and not the engine's. It is saved as at any start: over the
  text it was written on, and if the file has another text now, both are kept and the person is asked.
- *No file is lost to the sweeps of a start.* A start removes what its database does not know: the folder
  of an avatar (`avatars/`), the log of a terminal's harness, the folder of a move. After a choice that
  would be everything made since the backup, and after a new start everything. So what the chosen database
  does not know of these three is moved, before the sweeps run, into the folder with the damaged files.
  That folder is inside the data folder, so it is always a rename and never a copy. When a rename fails,
  the start goes no further: nothing is swept, the log and the command name the folder, the engine waits
  as before and tries again at each look.
- *The generation of the engine goes on.* The supervisor that still runs refuses an engine whose
  generation is lower than the last it accepted (`stale_engine_generation`), and it is that supervisor
  that holds the programs. So after a restore and after a new start the generation is one more than the
  highest of three: the supervisor's record (`ptyd-registry.json`, in the same folder, written before an
  engine is let in), the number in the chosen database, and that in the damaged one if it can be read. No
  clock takes part: the number ends at 2^32, and one jump too far could not be taken back. A record that
  is not there counts as zero, since no supervisor ran. If it is there and cannot be read, the choice is
  refused before anything is moved, and the command names the file. It does not guess. The way out is to
  stop the supervisor, which ends the programs, and to move that file away.
- *The number of the events goes on.* It would be given a second time, and a client that holds one of them
  could miss what came since. A restore also empties the stored events. The highest number that a client
  was ever sent is stored nowhere but in the damaged file, which may not give it, and the backup's own
  number plus a large step is the same number again at the second restore of the same backup. So the time
  is needed: the events go on from the highest of the milliseconds since 1970, the damaged file's number
  if it can be read, and the backup's, plus one. The number has 63 bits, of which a client reads 53
  exactly, and the milliseconds use 41.

  What is left is a wrong clock together with a damaged file that cannot be read: a clock that was ahead at
  an earlier choice, or one that is behind now (a dead battery). The numbers then start below those that
  were given.
- *All of that is one commit.* The start makes it right after the migration, before the sweeps, the
  supervisor and the first listener, and the file of the choice goes away only after it. So a
  crash in the middle never leaves a database with its old access or its old work.
- *What a client sees of it.* The Mac, the iPhone, the Windows and Linux app and Android take a snapshot
  on every connection. The emptied events are the second guard: a cursor below the new numbers gets
  `cursor_too_old`. One above them, which only a wrong clock can make, is refused as an internal error
  (`CursorAhead`). For these clients the snapshot ends that. For a program that keeps a cursor and never
  asks for a snapshot it does not pass by itself: it gets the error until it takes one.
- *What still holds the old access.* The migration of the restored copy makes a backup of its own, from
  before the reset. That is safe: nothing reads a backup but a restore, and every restore resets again.
  After a new start the engine has a new id and a new key, so the copies of them that an engine that
  refuses greets with (the pull request of the switch) are written again.
- *The programs.* Today a start closes the agent and language server processes that belong to no pane
  (`close_orphaned_agent_processes`), and leaves alone a terminal that belongs to none.
  - *Agents.* The commit above gives every agent pane a new process key. So all agent processes of before
    belong to no pane, and the first link with the supervisor closes them by today's rule, also when that
    link comes only at a later start. Until that link an old agent process still acts, as at any time the
    engine is down: it can end its turn and write files, in the mode it was started with. One thing is
    new: the commands of an agent (`terminal/create`) run as terminals, with a key of their own kind
    (`terminal:`), and those that belong to no agent are closed with them. The new process of a pane never
    starts beside an old one: it starts when the supervisor has said that the old ones are closed. Until
    then the pane says that it waits for its old process to end. When the supervisor is away it goes on
    waiting, and when the engine gives the close up (`engine.pane_close_given_up`) it says that the old
    process could not be ended, and the next link tries again. This wait is new code: today a link sees to
    the panes first and closes the processes that belong to none after that.
  - *Terminals.* A program in a terminal is the person's own and goes on. A harness that a person runs
    inside a terminal is such a program: it is kept, with the permissions it was started with. If the
    chosen database has the pane, the pane finds its program again. If not, an agent could work there and
    nobody would see it. So the engine gives each running terminal without a pane a new one, at that first
    link (until then the metadata holds that it is owed). Its folder is the one the program was started
    in, from the supervisor's record, and not the one it is in now. The pane goes into the workspace that
    holds this folder, into the innermost when one lies in another, or into a new one for the folder,
    which is not trusted. Each pane is a commit of its own, so one that cannot be made does not hold back
    the others: it is logged and stays owed, and the next link tries again. When none is owed, no program
    runs that has no pane. To end one, the person closes its pane. The command says before the yes how
    many terminals run and what each one is (its program and its folder, from the supervisor's record).

## What it needs and what comes later

| It uses, and all of it is there today | It does not need | The pull request of the switch adds |
|---|---|---|
| `lock_singleton`, the backups before a migration, `cursor_too_old`, the metadata table, `Hooks` | the marks of commits, the flusher, `NORMAL`, status 74, an engine that listens without a `Core` | the mark of an end with 74; the rewrite of the log before the look; the answers during the look and the wait; `storage_damaged` as an error on the wire, with its words |

Until then `storage_damaged` is a kind of the store and of the log, and has no code in `protocol.json`: no
answer could carry it.

## How it is proved

Through `Hooks` and with a page of the database overwritten. No test waits on a clock.

- **The mark.** A running engine reads the damaged page: the request is refused, the mark is there, and
  the engine goes on. A checkpoint whose flush fails (a hook) leaves it as well. A full disk and a refused
  request leave none.
- **The look.** With the mark the start finds the damage before a migration, and there is no new backup.
  Without it the start does not look. The file is read front to back before SQLite is asked (a hook sees
  the order). The look runs once, however long the engine stays. A clean one takes the mark away. A stop
  in the middle of one leaves it.
- **While it waits** the process lives, and a second engine for the same folder ends. With no choice made
  nothing in the data folder changes.
- **Each choice in turn.** The supervisor that was running welcomes the engine, also when the same backup
  is restored a second time. The moved files have every byte they had, the backup is still there, and the
  start goes on. The process is ended between any two of its steps, and the next start has the same
  result. A damaged backup moves nothing.
- **What a restore gives back.** One case for each name in the list of access: a device revoked after the
  backup is not paired, a trusted project is not trusted, an "always" answer is asked again, an agent that
  had every permission starts in the default mode. The panes, documents and tasks of the backup are there.
- **What a restore takes up.** One case for each row of the table: nothing is sent, started or typed,
  through ten minutes of ticks on the engine's own clock. A move in flight, on each side: nothing is
  packed, fetched or sent to the other computer, the row is final, and the worktree with a new file in it
  is still there.
- **The generation.** The supervisor's record is above the backup's number: the engine is welcomed. The
  record cannot be read: the choice is refused, the command names the file, and nothing has moved. The
  clock of the engine is set a year back and a year ahead: the generation is the same.
- **The files.** An avatar and a harness log made after the backup are in the folder with the damaged
  files, after a restore and after a new start.
- **Which backup.** Of three, two with the same schema and with the times of the files turned around, the
  command offers the right one. After the start that migrated two are left.
- **The way out is said.** With an engine that waits, `soyeht` without arguments and `soyeht status` name
  the command, and so does the last line of the engine's log.
- **After a restore** a client with an old cursor gets `cursor_too_old`, also when the restored engine has
  made more events than the client knew.
- **The agents.** Three of them run: one that the chosen database knows, one with a pane that it knows and
  a process that it does not, one whose pane it does not have. After the restore all three are gone, with
  a command that one of them ran, and each pane it has got one process, which began after the old one was
  closed. While the supervisor does not confirm the close (a hook) no new process begins, and the pane
  says why. After a new start none is left. The same when the supervisor is away at the choice and comes
  back two starts later.
- **The terminals.** A shell, and a stand-in for a harness inside a terminal, each with a pane the
  database has and with one it does not have: all four still run, all four have a pane that shows their
  output, and no
  second pane is made at the next start. When one of the new panes cannot be made (a hook), the others are
  there, and it follows at the next link.
- **A rename that fails** (a hook) leaves the avatar where it is, and the start waits. The next try goes
  on.

## Rejected

- **The engine restores the last backup on its own.** It can be weeks old. A person who still could have
  read most of the damaged file would lose it to a machine's guess.
- **A look at every start.** It reads the whole file each time, for a fault that leaves a sign (the times
  above).
- **The command repairs the file itself.** Two programs would have to agree on who has the database open.
  The engine has the lock already.

## Consequences

- A start after a sign of doubt takes longer: seconds for a database of a gigabyte, most of a minute on a
  busy machine.
- Damage no longer makes the service start an engine each second.
- An engine that waits for a choice is a process that runs and serves nobody. Until the switch lands only
  the log and the command line say why.
