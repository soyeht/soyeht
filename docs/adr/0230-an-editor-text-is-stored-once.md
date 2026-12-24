# ADR 0230: An editor text is stored once, as a change of the text before it, and what holds it names it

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

- `editor_texts(text_id, whole_id, seq, change, byte_count, line_count, ready, sum)`. A *whole* text has `seq`
  0 and its own name as `whole_id`. Every other row is a *change*: the text is the whole one with the changes
  1 to `seq` made in it. A change says, for each place, where in bytes, how many bytes go, and what comes.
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
  of every open file to count them, reads none.

*A change follows the last text of its whole one* (`UNIQUE(whole_id, seq)`). When a draft is thrown away its
changes go with it (below), so the disk text is the last one again. In the cases that are left (a conflict
while a draft goes on, a baseline changed hunk by hunk) the new text is a whole one. *The order of the
statements matters* when an undo or a revert replaces a draft: the draft's name is let go first, and the new
text goes in after that, as a change of the last text that is still named. The other way round it would follow
the dead draft and keep it.

*A new whole text.* After 1000 changes, or when they are together larger than a quarter of the text, the next
save writes the text whole under a new name, and the keys after it follow that one. Keys typed while that save
runs follow the old family. The commit that ends the save writes their changes again, as the first ones of the
new whole text, and gives the draft the last of them: they say places in the very text that is now whole, so
they are good as they are. That is one small row for each key typed in those moments, so a person who never
stops typing does not make the old family grow for ever. Reading 1000 changes takes 6 ms (below), so the
number bounds what opening a file waits. A file that cannot be saved goes on to 5000 changes, and then a key
writes the text whole.

### A large text goes in off the lock's long hold

A job that has a whole text to store (a save that starts a new one, a file opened for the first time, a change
of more than half) sends it in steps, through the posts a running job already has (`Core::posts`): each step
is one commit of one piece of at most 256 KiB, and other work passes between two of them. The row says `ready
= 0` meanwhile.

**The last piece, `ready = 1`, and the names in the file, the version and the review are one commit**: the one
that applies the result of the job. No other statement sets `ready`, and a trigger refuses a name of a text
that is not ready. So a text is ready exactly when something has named it, and from then on the triggers below
look after it. The first statement of a start, before the engine is shared, removes the texts that are not
ready. During a run the job that gave up removes its own.

Before the barrier each step has its own flush, so a whole text of 49 MiB, 196 steps, is answered after 2.5 to
3 s, where today it is one hold of 0.8 s. Nobody else waits for it. After the barrier it is about 0.2 s of
steps.

### A text that cannot be trusted

A row can be damaged on the disk, a change can be missing, and our own code can store a change with a wrong
place. Comparing lengths finds few of these, and the history has no other copy. So:

1. **A change can be checked by itself.** It holds the CRC-32 of the bytes it takes away and of up to 32 bytes
   on each side of its place, and the length of the text before it. Reading refuses a change where any of it
   differs. It costs a key a few hundred bytes to look at, whatever the size of the file. **It does not find
   every wrong place**: in text that repeats (equal lines, padded tables, minified data) the bytes at a place
   one period away can be the same. The next check finds those.
2. **A save reads back what it saved.** The job has the text in memory. Off the lock, on a connection that
   only reads, it reads the text of that name and compares the two. When they differ, it stores the text
   whole, under a new name, and logs that. So a mistake in how changes are made can cost no version and no
   saved text, in text that repeats either: it is found while the right text is still there. This read is the
   cost of the table "What reading costs", once in a save.
3. **A text that a job stored or saved has a CRC-32 of the whole**, computed by the job and written once into
   its row (`sum`), by the commit that names it as the disk text or a version. The start, `file.read` with a
   version and `file.revert` check it. It finds what the disk did later, also in the whole text a draft
   follows. It reads the text once more, which was not measured. CRC-32 is what the segments of the
   transcripts use. It is against accidents: who can write the database can write the sum.

*What stays open, and is accepted.* A draft between two saves has the first check only. A change stored with a
wrong place in text that repeats, and a crash before the autosave (500 ms after the last key), or while the
file cannot be saved, give back a draft that is wrong and is not refused. The table below does not cover it,
since nothing sees it. It takes a mistake in our own code, which the model test looks for, and a crash in that
moment.

*What a reader does with a refused text.* The store gives it back as refused, with the kind, inside the row
that names it. One refused text is never an error of the whole read, and never a failed start.

| Who reads | What happens |
|---|---|
| The start | The engine starts. A file with any refused text is not shown from the database: its first job reads the file on the disk, and the tab takes no key before that. The commit after it names the disk's text, whole and new, and no draft and no conflict. When a draft was lost by it, the row says so (`draftLost`, below) |
| The same, and the file is not on the disk either | The tab is there as for any file that is gone (`saveFailure`), with no text. Nothing is written to the disk until the person types |
| `file.read` with a version, `file.revert` | The error `file_version_unreadable`. The buffer stays. The versions whose changes come before the damage are read as ever; the damaged one stays in the list until it is pruned |
| The review of an agent's write | The review ends without a baseline: the text stays as it is, and there is nothing left to accept or reject |
| The job of a file whose tab is closed | Nothing is written to the disk, and what the job found is not recorded. The next opening does what a start does |
| The pass | It leaves the row as it is and logs it once |

*What the person is told.* Two additions to the contract, both in contract 09 with pull request 2. What exists
does not fit: a `saveFailure` would show a button that saves again, and no error kind says that a version is
in the list and cannot be read.

- **`draftLost`**, an optional field of the file, beside `saveFailure`: `true`, or absent. The pane says that
  the text that was not saved could not be read back, and that this is the file on the disk. No client is
  connected at a start, so it is state and not only an event, and it is **stored**, in a column of
  `editor_files` that comes with schema N: a restart before any client read it does not make the loss silent.
  The commit that lets the draft go sets it. The first change, save or revert that a person asks for after
  that clears it, in the commit of that request: it carries the revision of a file that was read with the
  field. An agent's write, a change on the disk, and a tab closed and opened again keep it.
- **`file_version_unreadable`**, an error kind, the answer of `file.read` with a version and of `file.revert`.
  The other versions are not concerned, and asking again does not help.

*A new text never follows a refused one*: it follows what the engine holds in memory, or it is whole. *The
triggers and the prune never read a text.* They use names, `seq` and lengths, so a refused text goes like any
other. When SQLite itself cannot read a page of a table, that is a damaged database and not a damaged text; it
has a design of its own.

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
- A text of an old row has no name in memory (`None`), and none is made up when it is read. Only closed files
  and versions have such rows in a running engine (below), so every text an open file holds has the name it is
  stored under.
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
takes the name too. What a crash can leave is a text that is not ready, which the start removes; there is no
text that is ready and has no name.

*What is more at stake than today:* one damaged page of a whole text now damages every text that follows it,
where today it damages one copy of several. It damages those after it and not those before. The history of a
file is the part that has no other copy, and the section above is about it.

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

**So the migration (schema N) copies nothing, and the engine turns the old rows into new ones by itself: the
open files at every start that finds one of the old form, the others in small steps.** It is one schema
version for all the pull requests below, so one backup. It adds the two tables, the triggers, and a name
column beside each of the five: `disk_text_id`, `draft_text_id`, `conflict_text_id`, `text_id` of a version,
`baseline_text_id`.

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

*How a row is turned.* One function turns a row, and only these call it:

1. **Every start that finds an open file of the old form**, for these files and their reviews, before the
   engine is shared, one transaction for each file. A start that is stopped half way leaves the rest old, and
   the next one goes on. A start reads all of those texts into memory already. Storing them again costs some
   14 ms a MiB, from the table above, so a few milliseconds for most people, and only once for each file.
   After it, no key, save or review ever meets the old form, and none of them has code for it. Two GiB of open
   text would take the 30 s of the window. When the disk has no room for it the start fails, as it already
   does when it has none for the backup or for the number of the start; the backup, made just before, needs
   more.
2. **A write to a closed file of the old form**: opening it, or a replacement across files. Its reviews are
   turned with it, in the same commit. Each is a job, and it sends the text in steps like any whole text. The
   steps come with pull request 4; until then it is stored in one commit, which costs what opening the file
   costs today. A change of its path only does not touch the texts, and a deletion needs no form.
3. **The idle pass, for the rest** (closed files with their reviews, and versions): one text at a time. A file
   and its reviews get their names together, in the last step. It begins when no request named an editor file
   for ten seconds and no job of the editor runs, and before each step it looks again: a request makes it stop
   after the step it is in. It reads the old text off the lock, in a read transaction that ends before the
   first step, since a long one would keep the log from starting again. A step a tenth of a second is 2.5 MiB
   a second: 1 GiB takes seven minutes. What is left is what still has no name, found by an index of those
   rows only, so it goes on after a restart and needs no record of its own.

*The pass does not look at terminals.* It is idle for the editor and not for the engine: an agent can print
for hours, and then it would never end. So it runs only with the barrier, where a step holds the lock for
about a millisecond. Without the barrier the same pass would take 12 to 15 ms ten times a second while
somebody reads a terminal, and that is not accepted.

*What bounds a step.* 256 KiB of new content, for every step but the last of each text. The last one gives the
name and empties the old column, which hands the pages of the old text to the free list without reading or
writing the text: 28 ms after the barrier for 49 MiB, 1 ms for 924 KB. That is the longest hold of the pass.
It happens once for each text of that size, and only while nobody uses the editor.

A failure is logged by its kind and the pass waits as any failing job does. The disk needs room for one file's
texts at a time: the space of the old rows is used again.

*The end of the old form.* No migration ever copies the texts: what is not acceptable at N is not acceptable
later either, and a schema number says nothing about how long people had. There are three ends, each at its
own time, and none of them stops the build of somebody else's change.

| | When | What goes |
|---|---|---|
| The data | on each computer by itself, when the pass has found nothing left; from then on a start asks the index once and stops | the old rows |
| The pass | in the **second minor release after the launch**, by a pull request of its own, on the list of that release | the pass and its schedule. Who used a release that has it, for some idle minutes, has no old row left. The pass must have been in the release before |
| The reader | stays, for whoever skips those releases. It goes only with a release that refuses a database from before N, which is a decision about updates and not about the editor | the function that turns, the old columns, the index |

Somebody who skips every release that has the pass loses nothing: the start turns the open files, a closed
file is turned when it is opened, a version is read in its old form, and old versions are pruned as new ones
come. What stays in the code for them is that one function and one way to read a version, in one file.

*The old columns* stay as long as the reader, empty, at some bytes a row. Dropping them rebuilds three tables.
When it is done there is no text in those tables any more, only names, so the rebuild copies a few hundred
bytes a row, and not what the table above says.

*The form of a change* is fixed with schema N, since no later pull request here may change the schema: the
first byte is its version, 1. After it come the length of the text before, the number of places, and for each
place, as variable-length numbers, how far it is from the end of the one before, how many bytes go, how many
come, the CRC-32 of the first check, and the new bytes. A reader refuses a version it does not know.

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
- One change with a wrong place, one that is missing, a piece with one byte changed: each is refused, the ones
  before it are read, the engine starts, and each row of the table above does what it says. A save whose
  stored text differs stores it whole.
- A start stopped between two open files of the old form: the next start turns the rest, and every file reads
  the same.
- A lost draft is still told after two restarts with no client, and until a person's first change of the file,
  not an agent's.
- Stopped after any commit of a stepped text, the next start leaves no text without a name.
- Typing without a pause through three new whole texts leaves no family longer than its bound.
- After any random run of keys, undos, saves, reverts, conflicts, agent writes, reviews accepted and rejected
  hunk by hunk, replacements across files, formatting, `file.watch`, tabs closed and opened, renames,
  deletions and writing documents: every named text reads as a plain model of them says, every text is named
  or comes before one that is, and no piece is without its text.
- The same run with the store closed without warning after each commit, and between the steps of a whole text.
- A deleted workspace, and a rename over the path of a closed file, leave no text.
- A key during a save, and a draft thrown away during one: the version has the text the job wrote.
- A database of the version before, with a draft, an empty draft, a conflict, a review and a full history:
  everything reads the same after the migration, after the start turned the open files, after the pass, when
  no old row is left, and without the pass, as for who skipped it. The migration's log is as long for a large
  database as for a small one.
- The pass writes at most 256 KiB in a step, and stops when a request names a file.
- A replacement across files with a closed file of the old form is not refused.
- Each test is shown to fail on the code without its part.
- Measured before and after: the holds of a key and of an autosave at 10 KB, 924 KB and 49 MiB, on Linux and
  on a Mac.

## Which pull requests

1. The index with the size of a version (migration 044), on its own. It comes first because it is ready. A
   start makes one backup for all the migrations it runs, so who gets both in one release has one.
2. **Schema N, the names.** Both tables, the triggers, `EditorText`, the function that turns a row and its use
   at the start and by a writer, refused texts with `draftLost` and `file_version_unreadable`, the sum of a
   saved text. A new text is whole; a key and an autosave behave as row 1. After #646 and #648, which change
   the same files. It needs nothing of the barrier.
3. **The changes**, with their own check and the save that reads back. A key, an undo, a revert, an agent's
   write and a change from outside store changes; the new whole text at a save; the row 3 numbers. No schema
   change. Nothing of 2 is replaced: what goes is one branch, "always whole".
4. **The steps and the pass.** Whole texts in steps; the pass, after the barrier only. No schema change.
5. The pass goes, in the release named above.

The measurements of this text were made with a test file that is not in the repository. Pull request 2 brings
it as an ignored test of `soyeht-store`, with its command in the file, and each later one adds its rows.

2 and 3 are apart only to be read apart, and should land close together: the first alone is worth half of the
burst, the two together nearly all of it.

## Consequences

- A key and an autosave cost the same under the lock whatever the size of the file, as far as the database
  goes.
- The database grows with what a person types and not with the size of the files.
- ADR 0047's "one history version" for each write stays. The version names the text.
- The old form is read in one file, for as long as a database from before N may be opened. A key, a save and a
  review never see it.
- A text the engine finds damaged is refused by itself. The engine starts, and the person is told when a draft
  was lost.
