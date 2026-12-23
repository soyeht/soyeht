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
still needs a written reason for the exact new value (ADR 0027). An entry that measures below it
passes, and the check prints it. A change may still lower the file itself.

Every entry is a count where lower is better: the clones and duplicated lines of each scan, the cap
of each file over 800 lines, the loose literals of each file, the swallowed errors and the counts of
the central objects. Three things keep a stricter rule:

- `version` must equal the scanner's: it says what the other numbers mean.
- `engine_production_panics` must be written as 0: no baseline edit raises it.
- A count above 0 whose measured source is gone (the directory of an area or of a central object,
  or `struct Core`) fails. Such a count reads as 0, which the exact rule caught and a maximum would
  pass while nothing was measured any more. The change that moves or removes the source points the
  check at the new place, or lowers the entry.

**The post-merge watch lowers the file.** `quality:check` writes what it measured to
`.cache/quality-measured.json`, with the commit. `post_merge.py` copies it into the record of a
green run as `quality_baseline`, so nothing is scanned twice. `main_watch.py --apply` compares it
with the file of that commit and, when something is lower, opens `main-watch/lower-baseline-<sha>`
with a commit that changes only `scripts/quality_baseline.json` to the measurement, and merges it
as it merges a revert (ADR 0092). It does nothing when:

- the run was not `pass` or `needs-measurement`, or a step of it was flaky;
- a measured number is above the file (it never raises one);
- `origin/main` is no longer the measured commit, asked before the branch is made and again after
  the push, which runs the pre-push hook and can take minutes;
- a lowering pull request is already open.

Its own failure changes no exit code of the watch: main is green. `watch.json` says what happened
in `baseline`. When the merged lowering is the only commit on top of the measured one, its tree is
the measured tree with the measured numbers, and the watch marks it as processed: it starts no run.
Otherwise the next pass runs the gate on it, finds the numbers equal to the file and opens nothing,
so a lowering cannot cause another.

**Two landings in a row.** A landing during the run of an earlier one makes the measurement old:
that pass lowers nothing, and the next one measures both and lowers once.

## The window

Between a landing that improves a number and the lowering, another change can add up to what the
first one removed and pass. The window ends with the first green run that finds main unmoved when
it finishes. A full run took 23 to 58 minutes on 21 and 22 December 2026 and the watch runs every
few landings, so it is about an hour when main is quiet and longer while pull requests keep
landing. A dry run does not end it: only `--apply` lowers.

It is accepted because what can slip through is bounded by what was just removed, the total never
rises above what main held before, and nothing is blocked or reverted meanwhile. The lowering then
records the number main really has.

A lowering is named by the culprit search only if it is wrong about the main it landed on: a change
that added to a number merged in the seconds between the last look at main and the merge. The
step `quality:check` then fails at the lowering, and its automatic revert restores the numbers,
which is the repair; the next green run lowers to what main measures with that change.

## Alternatives

- **Compare with the measurement of the last green main kept on the machine.** The same tree would
  pass on one machine and fail on another, and a pull request would fail for a number it cannot see.
- **Require a raised entry to equal the measurement.** A change that raises an entry while another
  lands an improvement would then measure below the file and turn main red after the merge.
- **Lower by scanning main again.** A second scan of several minutes to learn what the full run
  had just measured.
- **Lower a moved main.** The measured numbers may be below what the newer commit holds, which would
  turn main red.
