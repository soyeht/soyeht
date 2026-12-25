# ADR 0092: A cheap gate before the merge, a continuous gate after it, and an automatic revert

- Status: accepted; the desktop and e2e steps of the fast tier, the hosted check, the commits the culprit
  search may name, and the last runs before one is named, are amended at the end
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

## Amendment (2026-12-22): an edited pull request text is judged without a build

The hosted check (`.github/workflows/check-all.yml`) is what a landing waits for. It ran as one job for
about 50 minutes on a macOS runner, and started again on every `edited` event: a corrected body, or the
change of base after the branch below a stacked pull request landed, cancelled a run that was half done
and queued a new one. Of 40 runs, 15 were cancelled.

Three steps read the text: `forbidden-terms:scan` (title and body), `hardening:verification-not-weakened`
(the `Verification change:` lines) and `hardening:test-growth` (the `Test growth allowance:` line). They
are `pr_text_steps` in `check_all.sh`, the only steps that receive the `--event-file`;
`--pr-text only` runs them, `--pr-text skip` runs the rest of the tier, and a test proves that the two are
the whole tier. The workflow has three jobs:

- `merge-gate` (macOS; in parts since the next amendment) runs `--pr-text skip`, on `opened`, `synchronize` and `reopened`
  of a pull request into main, on a change of base to main, and on a push to main. It reads no text and gets no vocabulary. Its name carries the base commit it compared with, or zeros when the
  plan failed and there is none, so that a later run still finds a gate that failed.
- `pr-text` (Linux) runs `--pr-text only` on every event, so a missing line is red in minutes.
- `check-all` (Linux) is the verdict. It reads the title, the body and the base from the API when it starts
  (an event file holds the text of the moment the run was created, also in a rerun), runs the three steps
  on them, reads them once more, and is red when they changed meanwhile. It passes when they and the gate
  passed. In a run that has a gate it is the `merge-gate` of the run; in another it is the newest
  `merge-gate` check of the head commit. The job also runs when its run is cancelled, and is red then: an
  earlier green verdict must not stay the newest.

The steps of both halves compare with the first parent of the merge commit (main, or the branch below a
stacked pull request), not with the base commit that the event or the API gives, which stays old while the
base branch moves: against it, a gate step that another pull request removed would count as removed by this
one, a function that two others made longer as made longer by this one, and their files as files of this one. A checkout that is not the merge with the present base
branch (GitHub makes it again after a retarget) is refused.

**A gate starts only when the base is main.** Of 54 open pull requests, 21 were stacked on another branch, and
each push to one took every runner, a Mac too, for a combination that never lands. A pull request into another
branch runs only `pr-text` and `check-all`, which reads `check-all (waiting for merge-gate)`. Its gate starts when
its base becomes main, against main: an `edited` event that carries a change of base to main counts as a push.
GitHub sends it also when it changes the base itself, after the branch below was merged and deleted, but starts
no run at all for a pull request that conflicts with its base. Of 50 such changes, the 4 without a conflict
each started a run and the 46 with one started none, as is usual after a squash. The push that resolves the
conflict then starts the gate. Running an earlier run again starts none, because a rerun keeps its event.

An edit that starts no gate runs in a concurrency group of its own, so it cancels only an older run without a gate. An edit before
`merge-gate` ends is read by the `check-all` that follows it: the run of the edit reports
`check-all (waiting for merge-gate)` when the text passed, and a red `check-all` when it did not. An edit
after it makes a new `check-all`, red when a line it needs is gone.

**Reading the verdict by API.** GitHub keeps the earlier checks of a head, and creates the `check-all` of an
edit only when its `pr-text` has ended, about a minute later or more when runners are scarce. So a
head may land when its newest `check-all` passed and is newer than its newest `pr-text`, which passed
too. Newest is by the start: when one job is run again, GitHub gives the other jobs of its run new checks,
with higher ids and their old results and times. This prints 1 when the head may land and 0 otherwise,
also for a head with more than 100 checks:

```sh
gh api "repos/soyeht/soyeht/commits/$sha/check-runs?per_page=100" -q 'def newest($name): [.check_runs[] | select(.name == $name and .app.slug == "github-actions")] | max_by(.started_at // "9"); newest("pr-text") as $text | newest("check-all") as $verdict | if .total_count <= 100 and $text.conclusion == "success" and $verdict.conclusion == "success" and $text.started_at < $verdict.started_at then 1 else 0 end'
```

What remains is the time GitHub takes to create the run of an edit, some seconds. **A gate that failed only for a line
of the body** cannot happen any more: the gate stays green, and correcting the body gives a green
`check-all` in minutes, with no commit and no rerun.

Where a change of base starts no gate, it keeps an earlier one while the pull request changes no file that the gate did not compare, as
when the branch below it has landed. When it does (a retarget to a branch without the commits below),
the steps were selected without those files: `check-all` is red and says to push, or to close and reopen
the pull request (`scripts/hosted_gate.py`). It compares the set of files, not their content: the
gate built the head with the base it had then, as it does when the base branch moves without an edit, and
the full gate on main judges the combination.

## Second amendment (2026-12-22): the hosted gate runs in parts, with a build cache

The one macOS job took 48 to 56 minutes from its start, and started about 20 minutes late: macOS runners
are few, Linux runners are not. Two thirds of its steps need no Mac.

**Parts.** The job `plan` asks `check_all.sh --list` for the steps of the change and divides them by area
(`hosted_gate.py plan`): `checks` (the checks of every change, the tests of the gate scripts and
TypeScript), `engine` (with the end-to-end suites) and `desktop` (with the Rust core of the Android app)
run on Linux, and every other area runs on the Mac, so a new area is never left out. Each part is one
job that runs `check_all.sh --only` with its steps, as the two halves of the local gate do
(`gate_remote.py`), and gets the engine crates to test from the same plan. A part without a step gets
no job: a change of documents, of the gate or of the desktop client takes no Mac. The parts are together
exactly the steps of the run (the Mac may repeat a few, below), and a step is with the steps it needs; tests
prove both for each kind of change. `merge-gate` keeps its name and its base, and passes only when the plan and every part passed.

The engine differs on macOS in a few places: the crates of the operating-system seams and the files that name
a system or a processor in a `cfg`, ask for it at run time (`env::consts`) or use `libc`, whose types differ
(`MACOS_ENGINE` in `gate_plan.py`; a test of the `always` area finds a new one). For a change of them the Mac
repeats `engine:clippy`, `engine:clippy-contract-checks` (the gate builds with those checks on) and
`engine:test-changed`, with the `engine:build` whose programs the tests start. Linux runs them too, since it
compiles the other side of each `cfg`. Without this, a lint error or a failed test on macOS would show after the
merge, or not at all (below). `engine:source-rules` is not repeated, here or in the run of the third amendment:
its tests only read the sources, which say the same on both systems.

What the hosted check no longer shows before a merge: the clippy and the unit tests of the desktop client on
macOS; those of the engine for any other change; `engine:test-unchecked`, `security:fuzz` (which has targets of
`soyeht-platform` and `soyeht-ptyd`) and `security:attacks` on macOS, for every change; and the end-to-end
suites on macOS, with the TCC guard around them, which has nothing to check on Linux. The full gate on main has
them only when it runs on a Mac alone: with `--remote` it sends the engine, desktop and e2e steps to the Linux
host, and the guard says there that it skipped the TCC database and the log. The third amendment closes most of
that gap.

The first part of a pull request that fails stops the others: a Mac is not held for 20 minutes by a change
that cannot land. The price is that a push shows one failure at a time, and that a failure by chance on
Linux costs the Mac part its place in the queue. On main nothing is stopped, because each part has a cache to
save. The fallback, if a chance failure of `e2e:agents` on Linux starts to cancel Mac jobs that waited an hour:
only the `checks` part stops the others. It is the shortest part and runs no end-to-end suite.

**Cache.** Compared on the `engine` and `desktop` parts, with nothing changed between the runs (gate step
only, without setup; one run each):

| | engine, cold | engine, warm | size | desktop, cold | desktop, warm | size |
| --- | --- | --- | --- | --- | --- | --- |
| compiled dependencies (`target` after `cargo clean --workspace`) | 8:46 | 7:29 | 233 MB | 9:32 | 6:09 | 1574 MB |
| `sccache` directory | 7:33 | 4:01 | 473 MB | 12:48 | 5:09 | 1555 MB |

`sccache` it is. It knows a crate by what it was compiled from, so it also returns the crates of this
workspace that a change leaves alone. A whole `target` directory was not an option: cargo trusts file
times, which a checkout does not keep, and a stale build would pass for a fresh one. Swift's `.build` is
not kept either, for the reason given above. The pinned release of `sccache` is checked against its hash.

- Only a push to main saves, one cache for each part that compiles, under a key of the part, the runner,
  the lockfiles with the toolchain, and the day. When one of them is missing, the push runs every area
  and fills them; the next one is not cancelled by a later push. Any other push to main runs the steps
  that every change has, and takes no Mac.
- A pull request restores the newest cache of main and saves nothing. GitHub gives a run the caches of its
  own branch, of its base branch and of the default branch, and those of a pull request to no other one
  (["Restrictions for accessing a cache"](https://docs.github.com/en/actions/reference/workflows-and-actions/dependency-caching)),
  so nothing that a pull request compiled can reach main.
- `SCCACHE_CACHE_SIZE` bounds each directory. GitHub keeps 10 GB for the repository and evicts what was
  used least recently.

## Third amendment (2026-12-22): a Mac-only run once a day

After a merge the full gate runs with `--remote`, which sends every step of `REMOTE_AREAS` to the Linux host.
With the hosted check's suites on Linux too, no automatic run was left in which macOS ran the end-to-end
suites, the TCC guard, or the engine's integration tests that a `cfg` admits only there.

The run after each merge stays as it is: the Mac is the machine that has no time to spare, and `e2e:agents`
fails there by chance under load. Instead `post_merge.py --mac` runs those steps, and only those, on the Mac:
the `e2e` area, the engine's two clippy steps, `engine:build` and `engine:test`. The coordinator starts it once
a day and on demand; no timer of this repository does.

- `check_all.sh` stays the only list of steps. `post_merge_mac.py` selects from what it lists, and a step that
  was renamed is an error, not a shorter run.
- The result is a file of its own (`mac.json`), which nothing else reads. A day's commits are between two runs and
  the machine is busy, so a failure names steps and a log, and never a commit: no search, no revert.
- Every step runs once, also after another one failed. A rerun is no proof here: the guard compares with the
  snapshot of its own run, and passes when no suite ran in between. For the same reason the run after a merge
  no longer repeats `e2e:tcc-check` when it fails there: that rerun passed and a real privacy request was
  recorded as a flake. The record says `fail` with no culprit, so main is red until a person reads the log and
  nothing is reverted. To judge the step again, the suites and the two builds of their programs would have to
  be its prerequisites; that is left for later.
- A guard that could read neither of its sources proves nothing, so the result is `unguarded` and not a pass.
- It has its own lock and worktree, so it cannot delay the run after a merge. The price is a second build
  directory, and the load of both when they meet.

Still not checked on macOS by any automatic run: `engine:test-unchecked`, `security:fuzz`, `security:fuzz-long`,
`security:attacks`, the timing steps (a quiet Linux host is their reference) and the desktop client, which does
not ship there.

## Fourth amendment (2026-12-22): function lengths are reported after a merge

`hardening:function-length` compares a pull request with the main it started from. Two landings took one
function from 101 to 102 and from 102 to 121 lines, each within the limit on its own branch. The run after
them compared its commit with that commit's parent, and a later landing of the same batch hid the excess. Had
the second landing been the newest, the same excess would have made main red and reverted it.

After a merge a length is now a report and never a red main:

- Each of the pull requests passed its own gate, and the code works. A revert would take a working change out
  of main, and send it through the gate again, for a function a few lines too long.
- The gate stops at its first failure, and the ratchets run before every build. A red length would leave the
  builds and tests of the whole batch unrun.
- Nobody is held up meanwhile: a pull request is compared with the main that already has the long function.

The post-merge run gives the gate `--merged`, with which that step prints what it finds and passes, whatever the
cause: also for a single landing that skipped its gate. Before the merge nothing changes, and a fast run refuses
the option.

A report is worth something only while it cannot go quiet. So the run does not look for what grew since some
earlier commit: it lists every function of the commit that is over the limit (`post_merge_lengths.py`), with the
newest landings that made it longer. That needs no green main to compare with and no memory of earlier runs, and
an entry goes only when the function is short enough. The function above has been
split since, and none is over the limit now, so the list starts empty. `long_functions.json` in the health directory
holds the list of the newest main that was checked; a run of an older commit does not replace it, and a list that
is missing is reported as unknown. Every post-merge run, every pass of the watch (also one with nothing new) and
every fast plan prints it.

Lengths are not the only ratchet that two landings can break together. They can also take a file over its cap,
add up to more clones or duplicated lines than the baseline has, or leave a `pub` function that nothing calls.
Those checks hold the tree to a fixed state, so they fail on main whichever landing is the newest, main goes
red, and the culprit search reverts the second landing. That stays so, by choice: they were never invisible, and
the baseline is a maximum (ADR 0221), so an excess left on main would fail every pull request after it. A long
function fails none. The test growth limit and the `Verification change:` line apply to one pull request; added
up over several, they would refuse work that was allowed.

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

## Amendment (2026-12-24): the hosted Macs verify Swift code before the merge

The whole Swift tests, the dictation tests and the two app builds were steps of the full tier only. An
author who wanted them before the merge waited for the one build line of the owner's Mac, behind every other
change, or learned of a failure from main.

The hosted check now runs them for the pull request that changes Swift code, on two Macs: `gate mac` (the engine
programs and `swift test` of `apps/shared`) and `gate mac-apps` (the format check, the watch build, the dictation
tests, the Mac and the iPhone app, unsigned). They are parts of `merge-gate` like the others, so a change
whose Swift test fails there does not get a green `check-all`.

- One table says what a path selects: `APPLE_AREAS` in `gate_plan.py`, read by the local gate of both tiers and
  by the hosted one. `hosted_gate.py` adds the `full` steps of the areas `FULL_ON_MAC` that the plan selected,
  and takes out the fast steps that stand in for them. No path is named a second time.
- The area `swift` was too coarse for that, so three of its steps have an area of their own: `swift_client`
  (the client against the engine, which an engine change selects), `swift_format` and `watch_app`. The local
  fast gate is narrower for it: a change of the engine alone no longer runs the watch build, the format check or
  `swift build`, and the watch build runs only for what the watch app links. `test_gate_plan_apple.py` holds the
  table to `Package.swift`, the Xcode project and the paths the Swift tests read.
- The local fast gate has no new step.
- A hosted Mac never runs the editor measurement (a VM of the owner) or the Android app (its toolchains are not
  on the runner). A signed app and the owner's hosts are in no step of the gate. The log of the job `plan`
  names, in every run, each step of the full tier that the run leaves out and why.

What an event does to the Mac parts:

| Event | Base is main | Base is another branch |
| --- | --- | --- |
| open, push, reopen | the parts of the change, as part of the gate | the Mac parts alone, and only for Swift code |
| change of base | the gate runs, against the new base | the Mac parts alone, against the new base |
| edit of the title or body | starts and cancels nothing | starts and cancels nothing |
| merge or close | cancels what is running, starts nothing | the same |

The runs of the code of one pull request are one concurrency group, so a change of base also cancels the run
against the old base. Before this, nothing stopped a run when its pull request was merged. The landing of a
stack changes the base of each upper pull request to main seconds before it merges it: the gate that this
starts is now cancelled by the merge. The group is named by the number of the pull request and not by the ref,
because the ref of a merged pull request is main, whose run would be cancelled.

A pull request into another branch still has no gate: its Mac parts are a job that neither `merge-gate` nor
`check-all` waits for or reads. They cost one short Linux job for each push, one or two Mac jobs when Swift
code changed, and a second run when the base becomes main.

**A part that never ran is no verdict.** When a part does not pass, the job `parts-outcome` prints one line for
each. If one failed, the gate is red. If none failed and one never got a runner, `merge-gate` and `check-all`
are skipped, neither red nor green, and the job prints the command that runs the part again; nothing
reruns by itself. A landing that asks for a green `check-all` finds none newer than `pr-text` and waits. After
the rerun both jobs run and judge. If the outcome cannot be read, the gate is red. A part that a runner never took has no runner and no step, and its
conclusion is `cancelled`; a test that failed gives `failure`, in the step `Gate`. The first asks for
`gh run rerun RUN --failed`, the second for a fix. GitHub gives up on a queued job by itself: it was seen once,
on 2026-12-24, after 15 minutes, with that conclusion and the annotation "The job was not acquired by Runner
of type hosted even after multiple attempts".

**Two proofs, side by side.** The local full tier stays, and the Mac Studio line is a full alternative to the hosted Macs, not a fallback: a
change lands on whichever proof arrives first. On 2026-12-24 GitHub dropped 8 of the 11 Mac jobs that measured this change, for want of a runner, while its
status page, read once that afternoon, showed no incident. A good week is therefore no reason to remove the local path.

**Three Swift tests at a time on a hosted Mac.** Swift Testing starts every test at once, on a runner with 3
cores, and tests that wait for real time then fail. Measured on 2026-12-24 on `macos-26` with Xcode 26.6,
2135 tests of main `ef3adf5d7`, the whole suite each time:

| Tests at a time | Runs that passed | Seconds of a run |
| --- | --- | --- |
| no limit | 1 of 11 | 169 to 248 |
| 3 | 14 of 18 | 245 to 296 |
| 2 | 4 of 8 | 308 to 352 |

Nine of the twelve tests that failed without a limit never failed with one. The four red runs at three failed in
five tests: `manyLongTerminalsConnectOnceAndKeepTheirHistory`,
`aRequestWaitingBehindOthersWaitsAnotherWindowWhileTheEngineKeepsAnswering` (one run each; both changed since, #725),
`aMessageLightsBothPanesAndEachFlowEndsOnItsOwn` (one run; changed since, #726), and in three of the four one of
`agentTranscriptFollowsAgainAfterARequestTookItToTheEnd` and `agentTranscriptFollowsWhenTheRowItWasLeftAtIsGone`,
not changed yet on 2026-12-25 (#715). Three of the four red runs at two were the floor tests of the agent pane
(#753), the fourth the two transcript tests. No run of these numbers has the later changes.
The limit is `SWT_EXPERIMENTAL_MAXIMUM_PARALLELIZATION_WIDTH`, set in `check-all.yml` for the Mac parts only.
It is experimental, so a step before `Gate` fails when the Xcode of the runner no longer has that name.

The first part that fails still stops the others, so a red Linux part can hide the result of a Mac one. That
is a choice to look at again with a week of numbers.
