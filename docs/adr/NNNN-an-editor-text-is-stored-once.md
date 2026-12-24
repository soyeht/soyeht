# ADR NNNN: An editor text is stored once, and what holds it names it

- Status: proposed
- Date: 2026-12-24
- Amends ADR 0047 (what an accepted write, a save and a version store). Keeps ADR 0079, 0097 and 0147,
  and fits the design "A commit is flushed off the Core lock" (called *the barrier* here).

## Context

The editor keeps up to three texts of a file in its row (`editor_files`: what is on the disk, the draft, the
other side of a conflict), one in each version of its history (`editor_file_versions`, up to 200 versions and
50 MiB a file) and one in the review of an agent's write (`editor_agent_reviews.baseline_text`). Each of them
is a copy. So the same text is written again and again, inside a commit made under the Core lock:

| What happens | Copies written today | New text in it |
|---|---|---|
| A key (`file.write`) | the draft, and the disk text again, because the row is written whole | 1 |
| The autosave has written the file | the draft as the new disk text, and as a version | **0**: the key before it stored that text |
| Another program changed the file | the new disk text, and a version | 1 |
| An agent wrote the file | the new disk text, a version, and the review's baseline, which was the disk text | 1 |
| `file.revert` | the version as the new draft, and the disk text again | 0 |
| A conflict | the other side, the draft and the disk text again | 1 |

Under the lock this is time in which no terminal output, key or request of anybody passes. The barrier takes the
flush of a commit off the lock. It does not take away what is written: with `NORMAL` that is the whole hold.

## Decision

**A text is a row of its own, written once and never changed. A file, a version and a review hold its name.**

- `editor_texts(text_id, content)`. The name is a random 128-bit value that the engine gives a text when it
  comes into being in memory: a key's new draft, what was read from the disk, what an agent wrote. It is part
  of the value (`EditorText`, in `soyeht-store`: the name and the `SharedText`), and a clone has the same name.
- Writing a file, a version or a review writes a text only when no row has its name. That is a look into an
  index and reads no text.
- **So the autosave writes no text.** Its commit moves the draft's name to the disk text and to the new version,
  and empties the draft. The text got there with the key, in a commit whose mark was durable before the job
  could write the file (the barrier: work waits for the mark of its hold).
- A text goes when the last thing that names it lets go, in the same transaction. Triggers of the schema do it,
  on the change of a file's names and on the deletion of a file, a version or a review. They also fire when a
  row goes by a cascade (a workspace that is deleted, a path that is taken by a rename), so no code path can
  forget it.
- One function builds a file from its row and its texts. Today the same thirteen columns are written out in five
  queries.

There is no second connection, no file, no second database, no job and no sweep. Everything is in the one
transaction it is in today.

*Is a name a hash?* No. Two texts that happen to be equal are two rows. Equal texts share a row only when one was
made from the other in the engine: a save, a revert (the draft names the version's text and writes nothing), a
version kept from a conflict. A person who types a word and deletes it stores the text again, as today. A hash
would share those too, but it reads the whole text at each key and makes a wrong text out of a collision.

*The budget of a history* counts the size of each version, as today, also when it shares its text. So the limits
keep their meaning, and the database is smaller than they allow.

### What it costs under the lock

The statements and the commit, with the tables and triggers of this text, in the SQLite the engine is built with, on
the Linux host. Each number is the median: of 30 saves and 120 keys, and for 50 MiB of 3 and 12. *Now* is `FULL`, *after
the barrier* is `NORMAL`.

| Text | | Today: ms now / after the barrier | Pages of the log | With this: ms now / after the barrier | Pages |
|---|---|---|---|---|---|
| 10 KB | a key | 11.7 / 0.2 | 8 | 11.1 / 0.5 | 12 |
| | the autosave | 12.8 / 0.3 | 13 | 10.8 / 0.4 | 9 |
| | a change from outside | as the autosave | 13 | 8.0 / 0.6 | 15 |
| 924 KB | a key | 23.7 / 7.8 | 465 | 18.7 / 4.1 | 238 |
| | the autosave | 22.8 / 8.0 | 470 | 11.5 / **0.4** | 9 |
| | a change from outside | as the autosave | 470 | 18.1 / 4.2 | 243 |
| 50 MiB, the largest the editor opens | a key | 714 / 450 | 25,653 | 505 / 383 | 12,834 |
| | the autosave | 798 / 535 | 25,647 | 37 / **0.6** | 9 |
| | a change from outside | as the autosave | 25,647 | 473 / 362 | 12,825 |

- A small file pays 0.1 to 0.3 ms more for its extra rows. Next to the flush that is nothing, now; after the barrier it is
  a hold of half a millisecond.
- The numbers leave out the checkpoint. A commit that takes the log over 1000 pages also makes one under the lock
  (`checkpoint_long_logs`), which today a text of 2 MiB does and with this one of 4 MiB.
- So one long hold is left: a new text of tens of megabytes. It is a third shorter than today, and still long.

A key still writes its text whole. That is the next step and is decided after this one is measured: a journal of
edits, or one of the ways below for the draft alone.

### What is durable when

| | Today | With this |
|---|---|---|
| A key | its commit, before the answer | the same; after the barrier, the mark of its commit |
| The saved file | flushed and renamed by the job (ADR 0097), before the commit that records it | the same |
| `file.saved`, `file.changedOnDisk` | after the commit | the same; after the barrier they wait for its mark. Nobody else waits: an autosave has no request to answer |

The commit that names a text and the commit that writes it are the same one or a later one in the same log, so a
power cut that takes the text takes the name too.

### Crashes

Between any two commits the database is whole, since names and texts change together. The case ADR 0047 describes
(the file is renamed into place, and the engine ends before the commit) stays as it is: the next engine finds the
draft on the disk and records it, and now writes no text for it.

*Typing during a save.* The job carries the text it was given. If a key replaces that draft meanwhile, its row is
gone when the job ends. The commit then writes it again, because no row has the name. It costs one text, as a
change made by another program does, and today it costs two or three.

### The migration

The history has no bound over all files: it is 50 MiB for each file that was ever saved, and a closed file keeps
its own. So a migration that copies the texts has no bound either. Measured on the Linux host, with the backup
every migration makes first (`backup_before_migration`):

| Database | The backup | Copying every text, with its commit | The checkpoint after it | Log | Database after |
|---|---|---|---|---|---|
| 51 MiB, one file with a full history | 0.6 s | 0.4 s | 0.3 s | 51 MiB | 102 MiB |
| 1,021 MiB, 20 such files | 4.6 s | 9.5 s | 4.3 s | 1,028 MiB | 2,042 MiB |
| 946 MiB, 400 files with 200 versions of 10 KB | 6.0 s | 10.3 s | 5.9 s | 958 MiB | 1,899 MiB |

The host has a fast disk; a slow one takes longer in proportion. The copy would run as one transaction, before the
engine listens (`server::run` opens the store before it binds), so every client says that it is reconnecting for as long
as it takes, and the window on Linux and Windows stops waiting for an engine it started after 30 s (`autostart.rs`).
The disk needs the size of the texts twice more, for the log and for the database, beside the backup. The space of the old
rows is used again and not given back. A disk without that room refuses the migration, and then the engine does not
start at all.

**So nothing is copied.** The migration adds the table, the triggers and the columns with the names, which start
empty, and takes the same time for every database: half a millisecond for a column, in all three above. A row made
before it keeps its text where it is:

- the reading function takes the text by name, and the old column when there is no name;
- a file's row gets names, and its old columns are emptied, the next time it is written;
- an old version keeps its form until the limits of the history or the end of its file remove it. A version is
  never rewritten.

| | |
|---|---|
| Transaction | one, of a few pages: columns, one table, triggers |
| What the person sees | nothing more than the backup takes, which every migration has |
| A crash in the middle | SQLite undoes it, and the next start does it again |
| Free space | the backup, as today |
| An older engine on the new database | refuses to start (`FutureVersion`), as after any migration. The backup from before the migration is there |

*The price* is a second form of a version, for as long as old versions live, and four columns that stay in the
schema. It is one branch in one function, and a test opens a database with both forms. A later migration may
copy what is left, when there is little.

## The other ways

The first question for each is what it saves that the decision above does not. The autosave's commit is small rows
in all four. What is left is a **new** text: a key, a change by another program, an agent's write. Writing one off the
lock instead saves 4 ms of a hold for 924 KB and 0.36 s for 50 MiB, once the barrier is there.

### (a) A second connection that writes

The job inserts the text on a connection of its own; a small commit under the lock names it.

- *Hold.* The autosave as decided. A change from outside: small rows, instead of one text.
  **But a key waits for SQLite's one write lock**, under the Core lock, for as long as the other connection's
  transaction takes. Pieces of 256 KiB make it short and do not bound it: on a disk that hangs the key waits 5 s
  and then fails, which no key does today. The largest text the editor opens (50 MiB) is 200 such
  transactions.
- *Durable.* After the barrier's third pull request, when the flush after the naming commit is good. It cannot land
  before it.
- *Crashes.* A text that no commit named stays, and is removed at a start: safe then, since no job of an engine
  before can still run (the engine's lock), and never while the engine runs.
- *Migration.* As decided.
- *New mechanism.* Much: the connection and its rules (the open function, no checkpoint at close,
  `wal_autocheckpoint=0`, the look at the failed storage twice), texts in pieces, a sweep, and a test of its own
  for the wait that the hold check does not see.

### (b) A file for each text

The job writes and flushes a file; a small commit under the lock names it.

*Is it the same mechanism as the terminal's?* Half of it. The segment log of `soyeht-store/src/segments.rs` is a
stream: records of at most 64 KiB with offsets that go on, the oldest removed first at 32 MiB a pane, and every
record read when the log opens. An editor text is one piece of up to 50 MiB, removed in any order. So `Log`, `prepare`
and `commit` do not fit. What is under them does, and must be used and not written again: the private file that
follows no link, the write that can stop half way, `flush_to_disk`, `flush_directory`, the refusal under a lock
(`hold_cost::is_holding`) and the test's slow and full disk.

- *Hold.* The autosave as decided. A change from outside: small rows. The file and its folder took 14 ms to flush for
  924 KB and 149 ms for 50 MiB, off the lock. A key: as decided above, unless the draft is a file
  too. Then `file.write` becomes work off the lock with two flushes (the file and its folder) before its
  commit, and on a Mac `sync_all` empties the drive's own cache. Each key would answer later than today.
- *Durable.* The file and its folder are flushed before the commit that names it, so a name never points to a text
  that a power cut took.
- *Crashes.* A file that no commit named, and one whose last name went and which was not removed yet: a file may be
  removed only after the commit that lets it go is durable. Both are removed at a start by a list of the folder
  against the names. During a run the engine must know which files its jobs hold.
- *Migration.* As decided.
- *Reads.* `file.history` reads no text. A version (`file.read` with a version, `file.revert`) and the start of the
  engine read files. `file.read` of a version must then leave the lock.
- *Move, rename, delete of a file:* nothing for a rename, since the name is not a path. A deletion by a cascade
  names no files, so the sweep has to find them.
- *Deleting the person's data* removes the whole data folder already (`soyeht-service/src/data.rs`).
- *The backup* before a migration holds the names and not the texts. An older engine started on it would find
  versions whose files the newer one has removed.
- *New mechanism.* The folder and its sweep, a rule for files in use, reads that can fail after the row was found,
  up to 200 files for each file of the person.

### (c) A database of its own for the texts

The job writes and flushes there; a small commit in `soyeht.db` names it.

- *Hold and durable.* As (b): the job's own commit, with its own flush, is before the naming one, and keys never meet
  its write lock.
- *Crashes.* As (b), with rows for files: no foreign key and no trigger reaches over two databases, so a sweep.
- *Migration.* As decided, and the second file has a version of its own from then on.
- *Reads.* A second connection to read with, under the lock or off it.
- *New mechanism.* The most to keep: contract 07 says there is one database. Everything the barrier does for one is
  done for two: the probe at a start that writes the log over itself, the checkpoint job, every flush with a
  reader of its result, no checkpoint after a failure, the backup.

### Side by side

| | Autosave's commit | A change from outside | A key | New mechanism | Waits for the barrier |
|---|---|---|---|---|---|
| Today | 2 texts | 2 texts | 2 texts | | |
| **Named rows (decided)** | small rows | 1 text | 1 text | the triggers | no |
| (a) a second connection | small rows | small rows | 1 text, and waits for the other writer | a connection, pieces, a sweep | yes, pull request 3 |
| (b) files | small rows | small rows | 1 text | a folder, a sweep, files in use, reads off the lock | no |
| (c) a second database | small rows | small rows | 1 text | a second log, probe, checkpoint and backup | its probe with pull request 3 |

**Why the first.** It takes the whole text out of the hold that happens after each pause in typing, at every size, with
nothing that can be left behind. The others save one text more, once for each change that another program or an agent
makes. For a file of 924 KB that is 4 ms, and it costs a second place where texts live.

It does not solve the largest files: a change from outside to a file of tens of megabytes still holds the lock for a
third of a second. If that matters, (b) is the next step and not a different one. The names are what it needs too: the
text behind a name can move to a file above a size, and only the function that writes a text and the one that reads it
change. (a) should not be built: it is the only one that can make a key fail.

## How it is proved

- An autosave of a 924 KB draft adds no row to `editor_texts` and at most 20 pages to the log; a key adds one text
  and removes one; a change from outside adds one. Counted in pages, so no load can break it.
- After any random run of keys, saves, reverts, conflicts, agent writes, renames and deletions, the texts are
  exactly the named ones, and each file and version reads as a plain model of them says.
- The same run with the store closed without warning after each commit.
- A deleted workspace, and a rename over the path of a closed file, leave no text.
- A key during a save: the version has the text the job wrote, and the draft is the key's.
- A database of the version before, with a draft, a conflict, a review and a full history: everything reads the
  same after the migration, no old version is written, and a saved file has names. The migration's log is as long
  for a large database as for a small one.
- Each test is shown to fail on the code without its part.
- Measured before and after with the phase-one script: the holds of a key and of an autosave at 10, 100 and 924 KB.

## Which pull requests

1. The index with the size of a version (migration 044), on its own.
2. This: the table, the names, the triggers and the reading function, after #646 and #648, which change the same
   files. It needs nothing of the barrier and changes nothing the barrier relies on: one connection, one log.
3. The measurement, and with it the decision about the journal of edits.

## Consequences

- A save costs the same for a small file and a large one, except for the flush of the file itself, off the lock.
- The database grows about half as fast while a person edits.
- ADR 0047's "one history version" for each write stays. The version names the text.
- The schema has old columns that are empty for new rows, until a later migration removes them.
