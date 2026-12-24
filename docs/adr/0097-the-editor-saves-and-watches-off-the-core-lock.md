# ADR 0097: The editor's autosave and disk watch run off the Core lock

- Status: accepted
- Date: 2026-10-19

## Context

ADR 0095 took the terminal's disk flush out of the engine tick. The editor still did its disk
work inside the tick (`Core::poll_output`, `advance_editor`), under the Core lock:

- An autosave read the file, then `SystemFiles::write_text_if_unchanged` wrote a temporary
  file, ran `sync_all`, renamed it over the target and flushed the directory.
- The disk watch read every watched open file again every 250 ms (`WATCH_INTERVAL_MS`).

A flush, a rename and a directory flush take 10 to 36 ms on an idle disk and seconds under
heavy writes. While one ran, every request and the terminal output of every pane waited, the
failure ADR 0079 forbids and ADR 0095 fixed for terminal output.

## Decision

**The tick starts the work and a later tick applies it.** For each file whose autosave or
watch is due, the tick copies the inputs under the lock (the workspace folder, the relative
path, the text the editor believes the disk holds, and for a save the draft) and starts a
background job with `Core::spawn_background` on a thread of its own (`Background::run_alone`), so a disk that hangs
holds that file's job and no shared worker (the terminal's flushes use those, ADR 0095). The
copy holds the draft once and the disk text once; the checks that decide whether a result still
applies use only the file's path, disk revision and conflict flag. The job resolves the path, reads the file,
compares it, and for a save writes it with `write_text_if_unchanged`. It touches no editor
state. `apply_background` hands its result to `apply_disk_result` under the lock on a later
tick. The code is `editor/disk_effects.rs`.

**One job per file.** The save and the watch of a file share one background key per file, so
at most one write is in flight for a file, and a watch never reads half of a save. A file whose
job still runs stays due and is looked at again on the next tick.

**Moving, deleting or closing a file while its job runs.**

- `project.entry.rename` and `project.entry.delete` that meet a job working on a file they move
  or remove are offloaded (`project_entry_request`, ADR 0079): the request waits off the Core
  lock for the job's signal (`Done`, at most 1.5 s), then runs again under the lock, applying
  the finished jobs first. Without the wait, a write that is renaming its temporary file over
  the old path recreates the file after it was moved, and the saved text lands in the wrong
  place. Only the person who renamed waits; other requests and the terminal keep flowing
  (`tests/slow_disk.rs`). If the disk does not answer in time, the request is refused as
  `stale_version` and nothing moves; the person never sees that for a save that is merely
  slow. The apply step may ask to wait again, and the request says how many times: a rename
  waits once, so if another job started meanwhile (the person typed during the write and the
  next autosave began) its second pass refuses as `stale_version` instead; a delete waits up to
  twice (for the jobs that were running, then for the saves it started after them). The handlers
  refuse the same way for a job that started after the last pass. The jobs are found by their keys, so the job that saves a closed
  tab (whose file has no open tab or live pane) is waited for too.
- A tab that closes while its job runs does not wait. The file leaves the open set; when the job
  ends, its result is applied to the file's stored row, and a second job of its own saves what
  is left of the draft, typed after the first job began, as closing a tab promises. That job is
  applied like any other result. No false conflict appears when the file is opened again.
- A result for a file whose path changed since the job began is dropped (`Basis`), so a moved
  file is never marked saved by a write that went to its old place.

**A delete is a job of its own.** Removing a folder takes as long as what is in it, and the trash as
long as the volume, so neither runs under the lock (`editor/project_delete.rs`). Once the saves it
waited for are done and nothing refuses it, `project.entry.delete` starts a job on a thread of its
own (`run_alone`) and waits for it off the lock.

- *The job belongs to the engine, not to the request.* A delete cannot be stopped half-way, so it
  ends whoever still waits for it. When it ends, its result is applied under the lock: the tabs of
  what it removed close, `pane.closed` and the others are published, and the answer is stored under
  the request's idempotency key.
- *The request waits at most 8 s.* With the two waits for a save before it (1.5 s each) that is
  less than the 12 s a client waits. After it, the answer is `stale_version` and says that the entry
  is still being deleted, and the delete goes on. The folder may be partly removed by then. The
  same request sent again joins the delete that runs, or gets the stored answer once it ended.
- *Nobody else changes the path meanwhile.* A create, a rename (from or to) or another delete of
  the entry, of something in it or of a folder above it is refused at once as `stale_version`.
  The path is compared by the workspace's folder, so a second workspace on the same folder is
  refused too, and without letter case, because on many disks `Big` and `big` are one folder. On a
  disk that does tell them apart, a request under `Big` is refused too while `big` is being deleted,
  and the client asks again when the delete has ended. Until the delete has started, which is while
  it waits for a save, the requests behind it on the connection wait with it; after that they go on.
- *Everything else finds what it finds when another program deletes the folder.* A file opened
  meanwhile has its tab closed at the end. A tab with text typed (or written by an agent) since the
  delete began stays open with its text, says that the file is gone, and saving it creates the file
  again. A file written into the folder is removed with it, or makes the delete fail because the folder is not
  empty.
- *A delete that fails half-way*, or that the engine's end cuts short, leaves what it had not removed yet. No
  tab closes and no answer is stored, so it can be asked again. A failure is logged by its kind
  (`engine.project_delete_failed`); a client that was already told that the delete goes on sees
  the entry stay in the panel.

**An agent's reads and writes are jobs too** (`agents/effects.rs`). A write is flushed twice before it
is done, and a read is up to 1 MiB.

- *Where a path leads is asked off the lock.* The job of a read resolves the path and reads. A write has
  two jobs: the first finds the file its path names, and refuses one that is not the agent's to write
  (ADR 0151); the second writes it. The functions that resolve the path of an agent refuse a thread that
  holds the lock.
- *The decision is made under the lock, on a copy of the inputs, before a byte is written*: that the
  request is of the agent's own session, and, for the file the first job found, that the editor can record
  the change if it has the file open. The work gets that copy and nothing else.
- *The write goes to the file it was decided for.* The second job resolves the path once more. If a folder
  became a link meanwhile, the write is refused and logged (`engine.agent_write_refused`, `reason=moved`).
- *One job per agent runs at a time*, so its requests take effect in the order it made them, and a read
  or a command asked after a write sees it. Reads that follow each other go in one job. The write of
  a file the editor has open runs under that file's key, so it takes its turn with the save and the
  watch, and a rename or delete of the file waits for it.
- *The review is made from the text that reached the disk*, against the file as it is then. If the
  person typed meanwhile, their draft does not have the agent's text and its save would erase it, so
  the write is judged as any change of the file on the disk: a conflict that keeps both. Text that was
  typed and undone meanwhile left the file as it was, so the write keeps its review, and an open review
  of the same agent goes on.
- *A write that began cannot be taken back.* The file holds the old text or the new one, never a part.
  If the pane closes or its agent stops first, the change is still recorded as that agent's and only
  the answer is dropped. An interruption does not answer it as cancelled: the agent is told what
  became of it.
- *A disk that does not answer* cannot be interrupted either. After 60 s the agent is told so, for the
  request that is out and for those behind it, and may read the file before it writes it again.
  Nothing else is read or written for it until the work ends, and a write that ends then is still
  recorded as its own. The two jobs of a write share the 60 s, and so does the wait for another job on
  the same file. A write that had not begun when the agent was told is not made.
- *What the agent is told is what happened.* A write whose thread could not be started is answered as one
  that never ran, and is not looked for on the disk. A write that is on the disk but that the editor cannot
  record is told as done, and logged (`engine.agent_write_unrecorded`). It has no review: the editor's row
  keeps the old text, and its next look at the file takes the change for one from outside, without the
  agent as its author.

**One writer per file between comparison and rename.** The same folder can be open in two
workspaces, which gives two editor files, two keys and two concurrent jobs on one file. The
Core lock used to order their writes; `write_text_if_unchanged` now takes a lock per canonical
path (`editor/write_lock.rs`) around its comparison and rename, so the second writer sees the
first one's text and reports a change, which becomes a conflict instead of an overwrite.

**The result is judged against the file as it is when the job ends**, not as it was when the
job began:

- *Written.* The disk now holds the draft that was copied. The saved version is that text at
  the revision that was copied, with its author. If the draft is still that text, it is cleared
  as before. If the person typed meanwhile, the newer draft keeps its revision and stays dirty,
  and the next autosave writes it. `file.saved` is published with the document as it is now.
- *Changed.* The job found the disk different from what the editor knew, before writing, or
  because a write reported that the file changed in between (`write_text_if_unchanged` returned
  false; nothing was overwritten). The usual rules of contract 09 apply to the file as it is
  now: a draft equal to the disk finishes the save, a different draft is a conflict
  (`file.conflict`, both versions kept), and no draft reloads the disk. If the editor's known
  disk text changed since the job began (a revert, a reopen), the result is dropped and the
  next attempt reads again.
- *A change after the rename.* It is not seen by the job. The next watch or the next save reads
  the disk against the text just written, and finds a conflict or a reload. Nothing is lost:
  the written text is in the file's history.
- *The file closed meanwhile.* See above: the stored row is judged and finished.

A failing job backs off exactly as before (`schedule.rs`, `Streak`); its log lines are
collected by the editor service and returned by the next tick.

**The test seam is the existing one.** `Hooks::editor_disk` lets the test engine give the editor
a disk that does not answer while the marker `test-hold-disk` exists, the hold that also delays a
terminal segment's flush (`soyeht_store::segments::slow_disk`). No production code reads it.

## Consequences

- Requests and terminal output keep flowing while an autosave waits on the disk or a watched
  file is slow to read. `tests/slow_disk.rs` fails on the old code: no terminal frame and no
  answer to `engine.status` came before the save ended.
- An autosave reaches the disk one tick later than before, and `file.saved` follows the write.
- Still under the lock, because a person waits for the answer: creating and renaming a project
  entry (one filesystem change each). The save of a pending draft is
  not: closing a tab and deleting a file start it as one of these jobs (`start_pending_save`); the
  close does not wait for it, and the delete waits for it off the lock, as it does for a job
  already running (`project_entry_request`). A job that was running (a disk check) keeps the save
  from starting, so the delete starts it once the job ended, for the drafts nobody typed in since
  and whose save has not failed, and waits once more; a draft still there is refused, and says if
  its save failed.
- The jobs run on threads of their own (`Background::run_alone`), one per open file at a time,
  so their number is bounded by the number of open files. A hung mount holds one such thread
  per hung file for as long as it hangs, and nothing else: the shared workers stay free. The
  job is not cancelled (a blocked system call cannot be): that file is not saved or watched
  until the disk answers, a rename or delete of it is refused as `stale_version` after 1.5 s,
  and every other file and request keeps working. A delete on a hung mount holds its thread the
  same way, one per entry being deleted, since a second delete of it is refused. A cap on the
  threads is possible if open files on dead mounts ever become common.
