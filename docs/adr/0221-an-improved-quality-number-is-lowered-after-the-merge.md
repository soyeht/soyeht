# ADR 0221: An improved quality number passes, and the baseline is lowered after the merge

- Status: accepted
- Date: 2026-12-22

## Context

`scripts/check_quality.py` had to match `scripts/quality_baseline.json` exactly, so a change that
improved a number had to edit the file. The duplication of an area is one pair of totals: every
pull request that removed a clone from the engine rewrote the same two lines. Such pull requests
conflicted with each other, the true value after two of them was known only by scanning again, and
each landing made the next author merge main, run a scan of several minutes and push again, which
restarts the hosted check. An improvement was what blocked a merge.

## Decision

**The baseline is a maximum.** An entry that measures above it fails, as before, and raising one
still needs a written reason for the exact new value (ADR 0027). The reason counts only for the
change that writes it: since the file is now lowered by a commit that touches no reason, one that
`origin/main` already holds would otherwise justify the same raise a second time. An entry that
measures below the file passes, and the check prints it as below the baseline (it cannot know what
the change's own base measures). A change may still lower the file itself.

Every entry is a count where lower is better: the clones and duplicated lines of each scan, the cap
of each file over 800 lines (a generated output is not counted by the size rule), the loose literals
of each file, the swallowed errors and the counts of the central objects. Three things keep a stricter rule:

- `version` must equal the scanner's: it says what the other numbers mean.
- `engine_production_panics` must be written as 0: no baseline edit raises it.
- What the check no longer sees fails. Every path of the duplication scans (the areas among them)
  and of the central objects must exist while the file holds an entry for it, `struct Core`
  included, and a central count that goes from above 0 to 0 must be written in the file by the
  change itself. A renamed directory or type reads as 0, which the exact rule caught; a maximum
  would pass it, the watch would write the 0 and the ratchet would measure nothing from then on.

**The post-merge watch lowers the file.** `quality:check` writes what it measured to
`.cache/quality-measured.json`, with the commit. `post_merge.py` copies it into the record of a
green run as `quality_baseline`, so nothing is scanned twice. `main_watch.py --apply`, or
`--lower-baseline` for a watch that runs dry because reverts are made by hand, compares it with the
file of that commit and, when something is lower, opens `main-watch/lower-baseline-<sha>`
with a commit that changes only `scripts/quality_baseline.json` to the measurement, and merges it
as it merges a revert (ADR 0092). It does nothing when:

- the run was not `pass` or `needs-measurement`, or a step of it was flaky;
- a measured number is above the file (it never raises one);
- `origin/main` is no longer the measured commit, asked before the branch is made and again after
  the push, which runs the pre-push hook and can take minutes;
- its own pull request for that commit is already open.

A lowering pull request left open for an older main must never be merged, and would block the next
one: before it opens another, the watch closes it and deletes its branch (only branches of this
repository, not a fork's of the same name). A recorded measurement that has not the form of the file is reported as `failed`.

Its own failure changes no exit code of the watch: main is green. `watch.json` says what happened
in `baseline`. When the merged lowering is the only commit on top of the measured one, its tree is
the measured tree with the measured numbers, and the watch marks it as processed, dry run or not: it
starts no run.
Otherwise the next pass runs the gate on it, finds the numbers equal to the file and opens nothing,
so a lowering cannot cause another.

**Two landings in a row.** A landing during the run of an earlier one makes the measurement old:
that pass lowers nothing, and the next one measures both and lowers once.

## The window

Between a landing that improves a number and the lowering, another change can add up to what the
first one removed and pass. The window ends with the first green run that finds main unmoved when
it finishes. A full run took 23 to 58 minutes on 21 and 22 December 2026 and the watch runs every
few landings, so it is about an hour when main is quiet and longer while pull requests keep
landing. A dry run does not end it unless it runs with `--lower-baseline`.

What can slip through is bounded by what was just removed, and the total never rises above what
main held before. The lowering then records the number main really has.

**A lowering can turn main red through a pull request gated inside the window.** Say the file holds
261 clones. I lands and removes 3, so main measures 258. P, based on that main, adds 2 and passes,
260 being under 261. The watch lowers the file to 258. P then lands: it conflicts with nothing and
no gate runs again. Main measures 260 against 258, `quality:check` is red, and the culprit search
names P. The outcome is P's revert, and it is the right one: P made the number worse than its own
base, and the exact rule would have refused it before the merge.

**The landing rule** keeps that from happening. The gate checked the baseline of the newest main
that the gated commit held, which for a pull request's head is older than `origin/main` at the time
it ran. When `scripts/quality_baseline.json` on `origin/main` differs from that one,
`quality:check` runs again on the merge with the new main before the merge, with
`check_quality.py --if-baseline-moved <gated commit>`, which compares the file at
`git merge-base <gated commit> origin/main` with the file at `origin/main`. One rule covers a
head gated locally (the main it held), a commit of main (itself) and a merge ref (the main it was
built on).

The lowering itself fails the step when a change that added to a number merged in the seconds
between the last look at main and the lowering's own merge. The search then names the lowering, its
revert restores the numbers, and the next green run lowers to what main measures with that change.

## Reverting a change that was lowered

A change that removed clones and broke something else is reverted after its lowering may already
have landed. Reverting it alone would bring its clones back under a file that no longer holds them:
main would stay red on `quality:check`, and the watch does not revert a revert. So the revert
branch also reverts the lowerings merged after the culprit, newest first. A lowering is recognised
by what it holds, not by its name: a commit that changes only `scripts/quality_baseline.json`, and
only downward. When one of them does not apply, nothing is reverted, the result is
`red-not-reverted` and the reason names it. So a commit made by hand that only lowers the file is
taken for one and reverted with the culprit, which is harmless since the file is a maximum. Undoing
every lowering after the culprit also reopens the window above until the next green run.

A revert made by hand does the same: it reverts the culprit and, newest first, every such commit of
`git log --first-parent <culprit>..origin/main -- scripts/quality_baseline.json`. Restoring the file
raises it against main, so a gate run on that revert asks for a reason for each raised entry; write
them in that change (the check prints the entries), or merge it as the automatic one is merged.

## Alternatives

- **Compare with the measurement of the last green main kept on the machine.** The same tree would
  pass on one machine and fail on another, and a pull request would fail for a number it cannot see.
- **Require a raised entry to equal the measurement.** A change that raises an entry while another
  lands an improvement would then measure below the file and turn main red after the merge.
- **Lower by scanning main again.** A second scan of several minutes to learn what the full run
  had just measured.
- **Lower a moved main.** The measured numbers may be below what the newer commit holds, which would
  turn main red.
