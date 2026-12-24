# ADR NNNN: An editor text is stored once, as a change of the text before it, and what holds it names it

- Status: proposed
- Date: 2026-12-24
- Amends ADR 0047 (what an accepted write, a save and a version store). Keeps ADR 0079, 0097 and 0147, and
  fits the design "A commit is flushed off the Core lock" (called *the barrier* here).

## Context

The database holds the texts of the editor in five columns of three tables:

| Column | What it is |
|---|---|
| `editor_files.disk_text`, `draft_text`, `conflict_text` | what is on the disk, what the person typed and is not saved, the other side of a conflict |
| `editor_file_versions.content` | the history of a file, up to 200 versions and 50 MiB |
| `editor_agent_reviews.baseline_text` | the text an agent's write is compared with |

Each of them is a whole copy, written inside a commit made under the Core lock:

| What happens | Copies written today | New text in it |
|---|---|---|
| A key (`file.write`) | the draft, and the disk text again, because the row is written whole | one character |
| The autosave has written the file | the draft as the new disk text, and as a version | none: the key before it stored that text |
| Another program changed the file | the new disk text, and a version | what changed |
| An agent wrote the file | the new disk text, a version, and the review's baseline, which was the disk text | what changed |
| `file.revert` | the version as the new draft, and the disk text again | none |
| A conflict | the other side, the draft and the disk text again | what changed |
| Anything else that writes the row: `file.watch`, opening and reopening a tab, a replacement across files, accepting or rejecting a review, formatting, a writing document | the file's texts again | at most what changed |

Under the lock this is time in which no terminal output, key or request of anybody passes. The barrier takes
the flush of a commit off the lock. It does not take away what is written: with `NORMAL` that is the whole
hold.

**The largest files are the worst case, for every key.** The editor opens and edits a file of up to 50 MiB
(`EDITOR_HISTORY_BYTES`). In one of that size the commit of each key stops every terminal, every other key and
every request for 0.8 s now and for 0.4 s after the barrier, and for 1 s when it also has to make a
checkpoint, which at that size it does unless the job off the lock comes first.

## Decision

**A text has a name. It is stored once, whole or as a change of the text before it, and is never altered. A
file, a version and a review hold its name.**

- `editor_texts(text_id, whole_id, seq, change, byte_count, line_count, ready)`. A *whole* text has `seq` 0
  and its own name as `whole_id`. Every other row is a *change*: the text is the whole one with the changes 1
  to `seq` made in it. A change says, for each place, where in bytes, how many bytes go, and what comes.
- `editor_text_pieces(whole_id, n, content)` holds a whole text in pieces of at most 256 KiB.
- The name is a random 128-bit value the engine gives a text when it comes into being. It is never used twice.
- **A key stores one change**, some 100 bytes, whatever the size of the file: the edit it was sent, which the
  editor already has.
- **An autosave stores no text.** Its commit moves the draft's name to the disk text and to the new version.
  That the text is there stays true with changes: the key before stored the change, and the name of the change
  is the name of the text.
- A change by another program, by an agent, `file.revert`, an undo, an accepted review: one change too, from
  the first byte that differs to the last one. The job that read or wrote the file finds it, off the lock; in
  the engine it is one comparison of two texts in memory.
- A text is *whole* when there is nothing it follows, or when more than half of it changed.
- `byte_count` and `line_count` are in the row, so a snapshot (`snapshot_files`), which today reads every text
  of every open file to count them, reads none. A text that does not have the length its row says is refused
  as damaged, and never shown.

*A change follows the last text of its whole one* (`UNIQUE(whole_id, seq)`). When a draft is thrown away its
changes go with it (below), so the disk text is the last one again. In the cases that are left (a conflict
while a draft goes on, a baseline changed hunk by hunk) the new text is a whole one.

*A new whole text.* After 1000 changes, or when they are together larger than a quarter of the text, the next
save writes the text whole under a new name, and the keys after it follow that one. Reading 1000 changes takes
6 ms (below), so the number bounds what opening a file waits. A file that cannot be saved goes on to 5000
changes, and then a key writes the text whole.

### A large text goes in off the lock's long hold

A job that has a whole text to store (a save that starts a new one, a file opened for the first time, a change
of more than half) sends it in steps, through the posts a running job already has (`Core::posts`): each step
is one commit of one piece of at most 256 KiB, and other work passes between two of them. The row says `ready
= 0` until its last piece, and only a ready text gets a name in a file. The first statement of a start, before
the engine is shared, removes the texts that are not ready. During a run the job that gave up removes its own.

### Who removes a text

Triggers of the schema, in the transaction that lets the name go: on a change of each name of a file, on the
deletion of a file, a version or a review, and also when the row goes by a cascade (a workspace that is
deleted, a path a rename takes). They do one thing: of the family of the text that was let go (one whole text
and its changes), remove what comes after the last one that is still named, and all of it when none is. So a
version in the middle keeps what is before it, which it needs, and nothing else. The names are found through
one index for each of the five columns; the search begins at the last text of the family, which for a key and
for a pruned version is named, so it ends at the first look.

### What the rest of the engine sees

`EditorText` in `soyeht-store`: the name, how it follows the one before, and the `SharedText`. A clone has the
same name.

- Only two places make one: the store, when it reads a row, with the name it read; and the engine, for a text
  that is new, with a new name.
- **Two of them are equal when their texts are equal. The name takes no part.** `stage_replacement_file`
  compares a row it read twice, and the jobs of a closed file do too; those rows can be of the old form, which
  has no name to compare.
- A text of an old row has no name in memory (`None`), and none is made up when it is read. It gets one when
  it is stored again.
- The baseline of a review becomes an `EditorText` as well. Today it is a `String` that is read, copied and
  changed, twice for each write of an agent.
- `reconcile_reopened_file` takes the draft's `EditorText` as the disk text when the two are equal, not the
  text it has just read.

### What is durable when, and crashes

| | Today | With this |
|---|---|---|
| A key | its commit, before the answer | the same; after the barrier, the mark of its commit |
| The saved file | flushed and renamed by the job (ADR 0097), before the commit that records it | the same |
| `file.saved`, `file.changed_on_disk` | after the commit | the same; after the barrier they wait for its mark |

There is no journal to replay after a crash: a change is a row of the same database, committed in the
transaction that names it, and SQLite brings back all of a commit or none. The commit that names a text and
the one that stores it are the same one or a later one in the same log, so a power cut that takes the text
takes the name too. What a crash can leave is a text that is not ready, which the start removes.

*What is more at stake than today:* one damaged page of a whole text now damages every text that follows it,
where today it damages one copy of several. SQLite writes a page once and does not touch it again, a text
whose length is wrong is refused, and the file on the disk is still there. The history of a file is the part
that has no other copy.

*Typing during a save.* The job has the text it was given, and the key that came after follows it. The commit
names the text the job wrote, which is in the middle of the family, and the draft stays the last one. *A draft
thrown away during a save.* Its changes are gone when the job ends. The commit finds no row with that name and
stores the text again under it.

## What it costs under the lock

The statements and the commit, with the tables and triggers of this text, in the SQLite the engine is built
with, on the Linux host, on a busy machine: read the numbers as sizes and not to the last digit. Milliseconds,
medians. *Now* is `synchronous=FULL`, *after* is `NORMAL`, which is the hold after the barrier but not the
barrier itself. A *burst* is ten keys and the autosave after them, together. Every file has its full history
first, and the figures include taking old versions away. There is no figure from a Mac.

| 924 KB | A key, now / after | The autosave, now / after | A burst, now / after | A burst after, when commits make the checkpoints | Pages in the log, a burst | The database |
|---|---|---|---|---|---|---|
| Today | 25.6 / 6.9 | 25.5 / 6.5 | 287 / 80 | 204 | 5,122 | 53 MiB |
| 1. Names, every text whole | 15.2 / 3.4 | 13.8 / 1.5 | 175 / 36 | 95 | 2,385 | 52 MiB |
| 2. A journal for the draft, no names | 12.4 / 0.1 | 27.9 / 8.2 | 155 / 9.0 | 36 | 494 | 52 MiB |
| **3. Names, and changes (decided)** | 13.9 / **0.4** | 14.0 / **0.8** | 154 / **4.8** | **2.6** | **62** | **1 MiB** |

| 49 MiB | A key, now / after | The autosave, now / after | A burst, now / after | A burst after, when commits make the checkpoints | Pages in the log, a burst | The database |
|---|---|---|---|---|---|---|
| Today | 760 / 427 | 893 / 562 | 8,425 / 4,854 | 13,569 | 276,523 | 245 MiB |
| 1. Names, every text whole | 311 / 210 | 63 / 33 | 3,141 / 2,358 | 5,592 | 125,753 | 147 MiB |
| 2. A journal for the draft, no names | 14.4 / 0.1 | 715 / 555 | 1,189 / 556 | 944 | 25,154 | 147 MiB |
| **3. Names, and changes (decided)** | 12.1 / **0.3** | 12.3 / **0.5** | 138 / **3.3** | **3.0** | **59** | **49 MiB** |

| 10 KB | A key, after | The autosave, after | A burst, after |
|---|---|---|---|
| Today | 0.1 | 0.3 | 1.4 |
| **3. Names, and changes** | 0.2 | 0.5 | 3.0 |

- **Before the barrier** the flush is 11 to 14 ms of every number of row 3, and nothing here takes it away: a
  burst at 924 KB goes from 287 to 154 ms. After it, from 80 to 5.
- *A small file pays* 0.1 to 0.2 ms more a commit for its extra rows and indexes.
- *The checkpoint.* A commit that finds 1000 pages or more in the log makes one under the lock, and the job
  off the lock starts at 250 pages. The thresholds are on the log, not on one commit: today a key at 924 KB
  adds about 465 pages, so the log is due after one key and over the limit after three, and at 49 MiB every
  commit is a checkpoint. The column "when commits make the checkpoints" is the worst case, where the job
  never comes first. With row 3 a burst adds 62 pages, so a commit makes one after some 160 keys at the
  earliest, and the job has all that time.
- *A step* of 256 KiB: 12 to 15 ms now, 0.9 to 1.0 ms after. The worst of 196 was 183 ms now and 24 ms after,
  on a disk other work used.
- *Letting a whole text of 49 MiB go* holds the lock for 55 to 67 ms: its pages go to the free list. It
  happens when the last version of a whole one is pruned, which is once in 1000 keys at most. For 924 KB it is
  not to be told from the commit itself.

What reading costs, a text put together from its pieces and its changes in one pass:

| | Whole | With 100 changes | With 1000 | With 5000 |
|---|---|---|---|---|
| 924 KB | 0.7 ms | 0.9 ms | 6.7 ms | 134 ms |
| 49 MiB | 106 ms | 105 ms | 112 ms | 229 ms |

That is why the bound is 1000. The texts of open files are in memory, so only opening a file, a version
(`file.read` with a version, `file.revert`) and the start of the engine read any.

### What this does not solve

**What a key does in memory, under the same hold.** It copies the text, finds its lines again, counts them,
compares two copies, and brings the syntax tree up to date. The median of a key, on a release build, with
nothing of the database in it:

| The file | In memory |
|---|---|
| 924 KB of plain text | 3 ms |
| 887 KB of Rust, one small function on each line | 117 ms |
| 92 KB of text in a `.rs` file that is no Rust | 246 ms |
| 924 KB of the same | 2.5 s |
| 49 MiB of plain text | 247 ms |

So after this design a key in a file of 49 MiB still stops every terminal, key and request for a quarter of a
second, instead of two thirds of one after the barrier and a second or more now. And in a large file of code
the syntax tree, and not the database, is the hold: the files above were made for the measurement, and many
short items in one row are the hard case for the parser, but nothing bounds it. That is work of its own: the
tree brought up to date off the lock, and a buffer that changes in place instead of a copy. This text neither
helps nor hinders it. It is likely to be worth more than this one for a large source file, and should be
decided beside it.

**What is left of the database's part:**

- The flush of each commit, until the barrier.
- A text that has to be whole and cannot wait for a job (a baseline changed hunk by hunk, a text that follows
  nothing): one text in one hold, 1 to 4 ms at 924 KB, 0.2 to 0.3 s at 49 MiB. No key does that in a file that
  can be saved.
- Reading a version of a very large file (`file.read` with a version, `file.revert`): 0.1 s at 49 MiB, as
  today.
- Letting a whole text of 49 MiB go: up to 67 ms, once in a thousand keys.

## What was compared

**A journal without names (row 2)** makes the key small and leaves the autosave as it is: at the save the text
has to become the disk text and a version, and both are copies, so 8 ms at 924 KB and more than half a second
at 49 MiB. The pause after each burst of typing is where the hold would stay. The history stays 50 MiB a file.

**Names without a journal (row 1)**, which an earlier form of this text decided alone, makes the autosave
small and leaves one whole text for each key: seven times the burst of row 3 at 924 KB, and at 49 MiB two
seconds of it.

**Both** is less than either because the name of a change is the name of a text: there is nothing left to copy
at a save, and nothing to copy at a key.

| | Today | 1. Names | 2. Journal of the draft | 3. Both |
|---|---|---|---|---|
| Recovery after a crash | none | none | none, if it is in the database | none, and one statement for a text not ready |
| A version holds | a copy | a name | a copy | a name; the history of a day of typing is one whole text and its changes |
| A conflict holds | a copy of the other side | a name | a copy | a name of a whole text |
| "The key before the save stored the text" | in another column | true | true, and useless: the save needs it whole | true |

**Which first?** Neither the journal nor the names have to be thrown away for the other, if the tables are
made for both at once. A journal first would be built on the draft's column and rewritten when names come. So
the schema of this text is made in one migration, and the work is cut inside it (below): the names are what
the changes hang on. No pull request replaces what the one before built.

**Texts in shared pieces** (a text is a list of the names of its pieces, and a key replaces one piece) needs
no changes and no bound on them. A key would write a piece of some 32 KiB and the list, which for 50 MiB has
1600 entries. That is 10 to 20 pages where a change is 5, and somebody has to count who uses each piece. It is
not needed at these sizes.

**A second connection that writes, a file for each text, a second database for them.** They take what is left,
a new whole text, off the lock at once instead of in steps. (a) *A second connection*: a key would wait for
SQLite's one write lock under the Core lock, for as long as a disk hangs, and then fail, which no key does
today. (b) *A file for each text*: two flushes and a folder with its own sweep, reads that can fail after the
row was found, and a backup before a migration that holds names without texts. (c) *A second database*: a
second log, probe, checkpoint and backup, and no trigger that reaches over both. With steps of a millisecond
none of them saves anything a person can notice.

## The migration, and the end of the old form

Copying every text in the migration is not possible. The history has no bound over all files, the copy runs
before the engine listens, and the window on Linux and Windows waits 30 s for an engine it started:

| Database | The backup | Copying every text, with its commit and checkpoint | Log |
|---|---|---|---|
| 51 MiB, one file with a full history | 0.6 s | 0.7 s | 51 MiB |
| 1,021 MiB, 20 such files | 4.6 s | 13.8 s | 1,028 MiB |
| 946 MiB, 400 files with 200 versions of 10 KB | 6.0 s | 16.2 s | 958 MiB |

**So the migration (schema N) copies nothing, and the engine turns the old rows into new ones by itself, in
small steps.** It is one schema version for all the pull requests below, so one backup. It adds the two
tables, the triggers, and a name column beside each of the five: `disk_text_id`, `draft_text_id`,
`conflict_text_id`, `text_id` of a version, `baseline_text_id`.

*A row is all old or all new.* Which one is told by one column: `disk_text_id`, `text_id` or
`baseline_text_id` is `NULL` in an old row and never in a new one. The old columns cannot be dropped (that
rebuilds the tables, the copy again) and three of them are `NOT NULL`, with two checks on the draft. So **in a
new row the old columns hold the empty blob where today they hold a text, and `NULL` where today they hold
`NULL`**:

| Old column in a new row | Holds | Because |
|---|---|---|
| `disk_text`, `content`, `baseline_text` | `x''` | `NOT NULL` |
| `draft_text` | `x''` with a draft, `NULL` without | `CHECK((draft_text IS NULL) = (draft_author IS NULL))` |
| `conflict_text` | `x''` with a conflict, `NULL` without | `CHECK(conflict_text IS NULL OR draft_text IS NOT NULL)` |

An old row whose draft is the empty text has `draft_text = ''` and `disk_text_id IS NULL`, so it is read as
old, and the empty text is its draft. The new columns have checks of their own, which hold for old rows since
their names are `NULL`: `draft_text_id` and `conflict_text_id` only with a `disk_text_id`; in a new row a
draft's name exactly when there is a `draft_author`; and in a new row the old columns are empty.

*How a row is turned.* Always by a job, never by a key:

1. **At the file's own work**: when it is opened, and when it is saved. The job has the text in memory or
   reads it; it sends the disk text in steps, and the other side of a conflict too, and its last step gives
   the row its names, with the draft as a change of the disk text. Until then keys are stored as they are
   today, in the old form. A key does not make the job begin again, because it changes the draft and not the
   disk text; a disk text that changed meanwhile does.
2. **When the engine is idle**: one job for everything else (closed files, reviews, versions), one text at a
   time. It begins when no request named an editor file for ten seconds and no job of the editor runs, and
   before each step it looks again: a request makes it stop after the step it is in. It reads the old text off
   the lock, on a connection that only reads, as the checkpoint has one of its own. A step a tenth of a second
   is 2.5 MiB a second: 1 GiB takes seven minutes. What is left is what still has no name, found by an index
   of those rows only, so it goes on after a restart and needs no record of its own.

*What bounds a step.* 256 KiB of new content, for every step but the last of each text. The last one gives the
name and empties the old column, which hands the pages of the old text to the free list without reading or
writing the text: 28 ms after the barrier and 49 ms now for 49 MiB, 1 ms after for 924 KB. That is the longest
hold of the pass. It happens once for each text of that size, and only while nobody uses the editor.

A failure is logged by its kind and the pass waits as any failing job does. The disk needs room for one text
at a time: the space of the old rows is used again.

*The end of the old form.* The reader for old rows, the five old columns and the idle pass are deleted by
schema **N + 3**. It is written down where it cannot be forgotten: the code of the old form has the constant
`OLD_TEXTS_END = N + 3` and does not compile when `SCHEMA_VERSION` reaches it, so the migration with that
number has to remove it. That migration turns what is left by copying, in its transaction. There is nothing
left for a person whose engine was ever idle for some minutes between the two; for one who went from before N
straight to N + 3 it takes what the table above says, once.

| | |
|---|---|
| Transaction of the migration | one, of a few pages |
| What the person sees | nothing more than the backup takes, which every migration has |
| A crash in the middle | SQLite undoes it, and the next start does it again; of a pass, a text that is not ready, removed at the start |
| An older engine on the new database | refuses to start (`FutureVersion`), as after any migration. The backup from before it is there |

*The budget of a history* counts the size of each version as today, also when it is a change, so the limits
keep their meaning. Pruning still runs only when a version of the same file is recorded, and leaves the
versions that are kept.

## How it is proved

- A key adds one change, no piece, and at most 10 pages to the log, in a file of 10 KB and in one of 49 MiB.
  An autosave adds no text. Counted in rows and pages, so no load can break it.
- After any random run of keys, undos, saves, reverts, conflicts, agent writes, reviews accepted and rejected
  hunk by hunk, replacements across files, formatting, `file.watch`, tabs closed and opened, renames,
  deletions and writing documents: every named text reads as a plain model of them says, every text is named
  or comes before one that is, and no piece is without its text.
- The same run with the store closed without warning after each commit, and between the steps of a whole text.
- A deleted workspace, and a rename over the path of a closed file, leave no text.
- A key during a save, and a draft thrown away during one: the version has the text the job wrote.
- A database of the version before, with a draft, an empty draft, a conflict, a review and a full history:
  everything reads the same after the migration, and again after the pass, when no old row is left. The
  migration's log is as long for a large database as for a small one.
- The pass writes at most 256 KiB in a step, and stops when a request names a file.
- A replacement across files with a closed file of the old form is not refused.
- Each test is shown to fail on the code without its part.
- Measured before and after: the holds of a key and of an autosave at 10 KB, 924 KB and 49 MiB, on Linux and
  on a Mac.

## Which pull requests

1. The index with the size of a version (migration 044), on its own. It comes first because it is ready. A
   start makes one backup for all the migrations it runs, so who gets both in one release has one.
2. **Schema N, the names.** Both tables, the triggers, `EditorText`, the reader for both forms. A new text is
   whole; a key and an autosave behave as row 1. After #646 and #648, which change the same files. It needs
   nothing of the barrier.
3. **The changes.** A key, an undo, a revert, an agent's write and a change from outside store changes; the
   new whole text at a save; the row 3 numbers. No schema change. Nothing of 2 is replaced: what goes is one
   branch, "always whole".
4. **The steps and the pass.** Whole texts in steps, old rows turned at open, save and idle. No schema change.
5. Schema N + 3, whoever brings it: the old form ends.

2 and 3 are apart only to be read apart, and should land close together: the first alone is worth half of the
burst, the two together nearly all of it.

## Consequences

- A key and an autosave cost the same under the lock whatever the size of the file, as far as the database
  goes.
- The database grows with what a person types and not with the size of the files.
- ADR 0047's "one history version" for each write stays. The version names the text.
- Two forms of a row live until schema N + 3, with a job whose only purpose is to end the first one.
