# ADR 0047: Editor save, conflict, and history semantics

- Status: accepted
- Date: 2026-09-12

## Context

The editor contract requires a durable draft before autosave, conditional disk
updates, external-change detection, conflict preservation, attributed history,
and restart recovery. The wire does not define a separate conflict-resolution
method or an actor role for a write made outside the engine.

The event frame is limited to 1 MiB, while a file may contain more changed line
numbers than one event can safely carry.

## Decision

Every accepted `file.write` persists the complete draft and its authoritative
connection author before replying. The engine schedules one save 500 ms after
the most recent accepted edit. It revalidates the canonical path and compares
the current disk contents with the recorded base before an atomic same-directory
write. The temporary file is synchronized, renamed, and followed by a parent
directory synchronization.

The system save has a deterministic idempotency key derived from file and disk
revision. If the engine stops after the rename but before the database commit,
the next engine recognizes that disk equals the durable draft and finishes the
same version without losing or duplicating it.

The engine checks watched files at most every 250 ms. An external change with
no draft becomes the new buffer and one history version. Its author uses the
closed `human_local` role with client `filesystem` and display name `external
change`; this is a sentinel for an identity the engine cannot know. Changed
line identifiers are ordered and capped at the generated 2,000-line viewport
limit so the event remains bounded.

An external change while a draft exists stores the new disk contents separately
and raises `file.conflict`. Buffer and disk reads then expose the two versions.

An edit never ends a conflict. While it stands, a write, an undo, a redo, a
replace or a format changes the draft and stores it like any draft, keeps the
conflict and its disk revision, schedules no autosave, and answers
`conflicted: true`; a `file.save` without `keep` writes nothing. A save that
failed before the conflict is no longer told as a failure. Both texts survive
an engine restart.

A person ends a conflict by choosing, or by restoring a version. `file.save`
takes an optional `keep` (`draft` or `disk`) with the `baseRevision` of the
draft and the `diskRevision` the person was shown. `draft` makes the draft a
change of the text found on the disk and saves it on the next tick. The draft
keeps its revision, so an edit that another client sends at that moment is not
refused. `disk` makes the text found on the disk the text of the file under a
new revision and writes nothing. Both tell the clients with
`file.changed_on_disk`, which means that the disk text the draft is based on is
another one: they read the file again. When either text changed since, or the
conflict has ended, the choice is refused as `stale_version` and nothing
changes: of two opposite choices the second is told so, and a repeated request
is harmless. Only a person may choose. `file.revert` also ends a conflict by
adopting the disk version as the new base and scheduling an autosave of the
restored version.

A resolution replaces a text that is in no version yet, so it records that text
in the history first, in the transaction of the request that resolves: the text
found on the disk when the draft is kept; the text found on the disk and then
the draft when the disk is kept or a version is restored. The draft has its own
author, and the text found on the disk the author of an external change, as
above. The draft is the newer one because the history drops its oldest version
first, and the draft is in no other place. Without a conflict a revert records
the draft too, unless it says what the disk does: the autosave may not have
reached it, or keeps failing.

Another outside change during the conflict replaces the disk text of the
conflict, so the earlier one goes into the history too: when the engine sees
the change, when it finds it as a closed file opens again, and when the new
disk text is the draft's own, which ends the conflict.

A revision names one version in the history. A text that was not saved under a
revision of its own, as one that lost a conflict, takes the next free one, so
the revision of a version is at least that of the file when it was recorded
and orders the history; it does not name a state of the file.

Each completed engine or external write creates one attributed history version.
History remains bounded and paged by the store limits. Restoring a version
creates a new draft and therefore a new attributed version after autosave; it
does not rewrite or delete history.

## Consequences

No acknowledged draft depends on a pending file-system effect. A disk change is
never overwritten after the engine has observed it without being in the history
first, within the store's limits: a file's history keeps 200 versions and 50
MiB, and its newest three versions whatever their size. So both texts that a
revert replaces are still there after the save that follows it, also in a file
of more than 25 MiB; after that a large history drops its oldest as before. File
replacement by another process in the final comparison-to-rename interval
remains a local file-system race; the engine detects the resulting contents on
its next watch.

The sentinel author is distinguishable from a signed-in person or bound agent,
but it stays within the protocol's closed actor roles. A future protocol version
may add a system actor and a compressed changed-range representation.
