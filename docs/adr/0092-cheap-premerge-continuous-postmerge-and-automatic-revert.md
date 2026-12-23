# ADR 0092: A cheap gate before the merge, a continuous gate after it, and an automatic revert

- Status: accepted; the desktop and e2e steps of the fast tier, the commits the culprit search may
  name and the last runs before one is named are amended at the end
- Date: 2026-10-16

## Context

ADR 0089 split the gate in two, but its fast tier still ran heavy work before the merge: the
Mac and iOS app builds, the engine and desktop integration tests, the Swift and dictation test
suites. On one shared machine that took 30 to 50 minutes per pull request, and the merges
queued behind it. The aim is the model of a repository that merges many changes a day: no
global lock before the merge, only cheap checks before it, the integration tests after it on
main, an automatic bisect and an automatic revert, and a review only for risky changes.

## Decision

**The fast tier is cheap.** It runs every `always` check and, for the selected areas, format,
lint, a build and the unit tests, in a few minutes on a warm cache:

- engine: `fmt`, `clippy -D warnings`, `cargo build` of the workspace and
  `cargo test --lib --bins` of the changed crates and their reverse dependencies;
- desktop: `fmt`, `clippy` (both feature sets) and `cargo test --lib --bins` (amended below:
  the whole `cargo test`);
- Swift: `swift format lint` and `swift build` of `apps/shared`;
- TypeScript: install, `check`, `test`.

These are `full`-only steps now, run by `scripts/post_merge.py` on main: the Rust integration
tests (`tests/` directories, which start sibling binaries) as `engine:test` and
`desktop:test`, `swift:engine-binaries`, `swift:test-shared`, `swift:test-dictation`, the Mac
and iOS app builds (`check_mac.sh --fast` and `check_ios.sh --fast` are gone), e2e, the editor
measurement and the timing tests. The sibling-binary edges of `gate_plan.py` (`TEST_EDGES`,
the platform and the CLI always tested, the Swift suites launched by engine binaries) went
with them: a unit test starts no other crate. A fast step that builds in place of a full test
is named `<full id>-build`. Moving steps from `both` to `full` weakens a step
the verification ratchet watches, so the pull request that makes the move carries a
`Verification change: removes step <id> because <reason>` line for each step; later pull requests
are held to the new set of steps (ADR 0027, amendment).

**A gate-script change still runs everything, except a test-only one.** A change to the
scripts that run the gate upgrades the run to the full tier (ADR 0089), because a partial run
cannot vouch for them. A change to `scripts/test_*.py` alone no longer does: it selects the
`always` and `gate_scripts` areas, whose steps run those tests, and still asks for a review. Beside the script
it tests, the script decides.

**The gate runs continuously after the merge, and a confirmed culprit is reverted.**
`scripts/main_watch.py` fetches `origin/main`; when it moved since the last pass recorded in
`.cache/main-health/watch.json`, it calls `post_merge.py` once on the newest commit, a batch
of every commit that landed meanwhile. `post_merge.py` is unchanged in kind: it reruns a red
step once (a pass is `flaky` and blames nobody) and otherwise runs the step on the last green
main as a control: a step that fails there too is the host's (result `host`, nothing is
reverted), and only one that passes there starts the search of the commits since. On a confirmed
single culprit, `main_watch.py --apply`:

1. creates the branch `main-watch/revert-<sha>` from `origin/main` and reverts the culprit on
   it with `git revert` (against the first parent for a merge commit);
2. pushes the branch as a new branch, never forced;
3. opens a pull request titled "Revert <subject>" whose body names the failing step, the
   commits and the log file; it holds no text of the log, which is local and unscanned;
4. merges it with `gh pr merge --squash`. The revert skips the fast gate: it restores a state
   that was green.

It does not revert, and records and reports instead, when the culprit is ambiguous (several
candidates because some commits cannot run the failing step), when the run was flaky or `host` or the
failing step is unknown, when the culprit is itself a revert, when it was reverted already,
when the revert does not apply cleanly, or when the pull request cannot merge (it stays
open). It touches only its own revert branch and never rewrites history. `--dry-run` is the
default; the coordinator runs it with `--apply`. Main is kept green by reverting the
culprit; its author re-lands a fixed change.

**A remote host runs the Linux-capable steps.** `post_merge.py` and `main_watch.py` take
`--remote HOST --remote-root PATH`. The steps of the areas `engine`, `desktop`, `e2e` and `timing` then
run on the host over ssh through `scripts/remote_gate.sh`, which fetches the commit, checks it
out in a persistent worktree of the checkout at PATH and runs
`check_all.sh --tier full --only STEPS` there. The remaining steps (the Swift packages, the
Mac and iOS apps, the editor measurement, the dictation tests, the `always` checks and the
`gate_scripts` unit tests) run on the local machine, after the remote ones. (The timing steps
first ran here; they moved to the host because a latency limit is only meaningful on a quiet
machine, `docs/dev-local.md`.) An unreachable host, a
missing checkout or script, or a commit that cannot be fetched is a problem of the machine:
nothing is recorded and nothing is reverted. The interface is in `docs/dev-local.md`.

**A missing editor measurement is not a red main, and the gate runs in a warm worktree.** The
editor check validates the VM1 report `.cache/editor-performance-vm.json`, which a fresh worktree
does not have. `post_merge.py` and `main_watch.py` take `--editor-meter REPORT` (env
`SOYEHT_EDITOR_METER`) and copy the report into the run's worktree before the gate. When
`editor-performance:check` fails with "missing ..." or "editor paths changed; measure this editor
version again on VM1", the run runs the steps the check hid and, if they pass, is recorded as
`needs-measurement` with the editor tree hash to measure: in the health record and in `watch.json`,
with exit code 4. It starts no culprit search and no revert, and `main_watch.py` leaves the pass
open; the commit runs again once `--editor-meter` names a report carrying that hash. Any other
failure of the check, a latency of 8 ms or more on a matching hash included, stays red. The
second change is `--worktree DIR` (env `SOYEHT_POST_MERGE_WORKTREE`): the run reuses one
persistent worktree instead of a temporary one, with `git checkout --detach --force` and
`git clean -fdx` that keep `engine/target`, `apps/desktop/target`, `.cache/apple-packages` and the
VM1 report, so a Rust build is no longer cold. The Swift `.build` directories and Xcode's derived
data are not kept: their incremental builds miss cross-module changes across checkouts (a default
argument added to generated initializers left stale test objects and an "Undefined symbols" link
error). The culprit search probes in the same worktree. Only a worktree the script created, marked
in its git directory, is reused: the main checkout, the checkout the script runs from, any other
worktree and any other directory are refused, so the force and the clean cannot reach anyone's
work. A relative path is resolved before any check. A worktree that cannot be prepared (a
killed git left `index.lock`) is recreated, and the persistent worktree is never removed as a
stale one. The Rust half of the editor check is the engine step `editor-performance:rust`, run
before the check and, with `--remote`, on the quiet Linux host. A timing-sensitive step (that one
and the `timing` area) records the host's load average, and one that fails on a busy host is rerun
once on the remote host, or after the load drops, before main is called red: the extension of the
flaky rerun above (see docs/dev-local.md). A host that stays busy, or a rerun on the remote host that
passes where the Mac failed, blames no commit: the result is `flaky`. The probes of a latency failure run older commits with the
newest report: a probe that fails as stale or missing is skipped, so such a commit is never
blamed and the revert is not made on a guess.

Known limits, left as follow-ups: the editor hash rule (`editor_path`) comes from the running
script, not from the commit under test, so a commit that changes the rule is judged by the old one;
and the lock is per health directory, so two runs with different `--health-dir` values and the
same `--worktree` are not serialized.

**Review is for risky changes.** `gate_plan.py` keeps `review: required|optional`
(ADR 0089). A pull request whose plan says `optional` merges on a green fast tier with no
separate reviewer; one that says `required` is reviewed by a second agent first. The full
tier after the merge, and the revert, are the safety net for what the fast tier cannot see.

## Consequences

Most pull requests merge in minutes. A change can reach main with a failure that only a
post-merge step finds; it is then reverted by the next pass, usually within one full-tier
run. Until then main is red, the plan prints the warning, and a pull request that touches the
affected area should wait for the revert. A culprit whose revert conflicts with later work, or
that is itself a revert, needs a person.

## Amendment (2026-10-26): the desktop tests and e2e run before the merge

Two regressions reached main because the fast tier could not see them. #622 changed the order
of `file.save` and broke `apps/desktop/crates/soyeht-client/tests/engine.rs`, which only the
full `desktop:test` ran; #635 changed the usage probe and broke `e2e:editor`, which only the
full tier ran. Both were found by the run after the merge and fixed by a second pull request.

The desktop's `tests/` directories drive the client against a scripted engine socket, start no
sibling binary and take a few seconds (`desktop:test` has a median of 34 s, against 47 s for
the stand-in measured on a loaded slot). They are not the heavy integration tests this ADR
moved out. So:

- `desktop:test` runs in both tiers and `desktop:test-fast` is gone;
- the e2e suites run in the fast tier when the engine selection is the whole workspace or its
  reverse closure holds a program they start (`E2E_PROGRAMS` in `gate_plan.py`): the area `e2e`
  is derived from the engine selection, not from a path. About 23 s of suites plus the two
  builds. `engine:build-product` and `engine:build-test-engine` are `e2e` steps placed after
  every `cargo test` of the engine, because `cargo test` relinks `target/debug/soyeht-engine`
  with the test hooks (ADR 0091). The engine integration tests (`engine:test`, 220 to 340 s)
  stay in the full tier. The remote host runs the same steps in the same order
  (`remote_gate.sh` calls `check_all.sh --only`, which runs in file order).

The cost is paid by the unit tests of the gate scripts, which the `always` area ran on every
pull request (about 190 s: `post-merge:unit` 100 s, `quality:unit` 35 s, `main-watch:unit` 29 s,
and the waiver, list and timings tests). They are the area `gate_scripts`, selected by a change
under `scripts/`, `contracts/*.py` or `.githooks/` and by the full tier. `gate-plan:unit` stays
in `always`: it reads engine and desktop sources through `CROSS_READS`, so any change can break
it. Moving them out of `always` weakens the step the ratchet watches; the pull request carries
a `Verification change: removes step <id> because <reason>` line for each.

## Amendment (2026-12-22): a commit that cannot reach the failing step is not its culprit

The timing step `engine:timing-frame-dense` failed on main `3b119ae6e` and again on its rerun, passed
on the last green main, and failed on `53ce5f16b`: the search named that commit and planned its
revert, and the merges stopped. The commit changes no file under `engine/`. The step ran the same
code on both sides, on a Linux host whose load (37 to 52 on 56 processors) is under the limit that
makes a probe inconclusive. The control run says that a step can pass on this host now; it does not
say that a later failure is the commit's.

So the last thing asked before a commit is named is whether it can have done it. `gate_plan.can_break`
answers with the plan's own rules, those of the checkout that runs the watch, applied to the workspaces
and vector readers of the commit's tree. A commit whose paths do not select the engine (`CROSS_READS`
included), and that changes no vector file an engine source reads (the `tests/` directories included,
which the fast plan leaves to the full tier) and no other file an engine test reads (below), cannot
break a step of the areas `engine` and `timing` (the timing steps are tests of the engine crate). The run
is then recorded as `host`, as when the control fails: no commit is blamed, no revert is planned, and a
later pass runs the head again.
The record keeps the commit under `cleared` and the host's load after the search (`load_after_search`);
that of a timing-sensitive step also has `load`, from before its rerun.

- The answer is "it can" whenever the plan cannot tell: an unknown path, a workspace that cannot be
  read, any other area. The reads of the Swift packages, the app builds and the suites are not held to
  the table by a test, so no commit is ruled out for their steps.
- The plan selects everything for three files that no engine step reads: the desktop's `Cargo.toml` and
  `Cargo.lock`, and `THIRD-PARTY-NOTICES.txt` (all three were in the commit above). The search leaves
  them out (`NOT_READ_BY_THE_ENGINE`, which a test holds to the engine's sources); the fast tier is
  as wide as it was.
- One engine test reads sources the plan does not select the engine for: `tcp_listeners.rs` of
  `soyeht-platform` walks `apps/desktop/crates/`, so a listener bound there passes the fast tier and
  fails `engine:test` after the merge. Such a commit stays a possible culprit of an `engine` step
  (`READ_BY_ENGINE_TESTS`). It is ruled out for a `timing` step, which runs one test of `soyeht-engine`:
  the commit above changed those sources too. A test holds every path that an engine source names from
  the root of the repository to that list or to the plan. Neither it nor the scan behind `CROSS_READS`
  sees a path built at run time.
- Only the commit the search ends at is asked about. A range with several candidates is reported as
  before, and reverts nothing.

## Amendment (2026-12-22): a commit is named only after the step passes before it and fails on it again

Two audio tests of `swift:test-shared` failed on main `c70f86751` while other test runs used the Mac's
audio device, and the search planned the revert of `4d0d8c223`. That commit changes the package the step
builds, so its paths say nothing. The control and the probes run once each, minutes apart: a host that
breaks and recovers in between, or a test that fails now and then, blames whatever commit it met.

So before a commit is named, the step runs once more on the commit before it (the last green main when
the commit is the first since) and, when it passes there, once more on the commit.

- It passes before and fails on the commit: the commit is the culprit, as before.
- It fails before: the result is `host`, with no culprit and no candidate. `host` and not `flaky`, because
  the pass must stay open: a `host` run is done again after 30 minutes, and the steps after the failing
  one have not run on this head. The step enters `flakes.json` (`failed-on-green`), so a second time in
  ten runs makes it `chronic`. That counts heads: the retries of one head are one time. The last green main
  does not move, and the gate plan prints a note, not the warning that main is red.
- It passes on the commit: the result is `flaky`, counted in the same way.
- A run that says nothing (the gate cannot run, or a timing step fails on a busy host): the commit stays
  a candidate, which nobody reverts.

A `host` or `flaky` result of these runs keeps the commit in the record as `suspect`. The opposite error stays
possible: a commit that makes a step fail only sometimes is recorded as `flaky`, the pass closes, and
`chronic` is the only net, with `suspect` as the place to start looking.

The watch reverts on this evidence and not on the name alone: a record that names a culprit without the two
runs under `recheck` (an older version wrote it) is a candidate.

A control that fails twice is counted in `flakes.json` too: it is the same evidence. The cost is at most
two more runs of one step, only when a commit is about to be named.
