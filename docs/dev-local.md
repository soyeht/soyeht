# Run the new Dev profile

Hosted CI (`.github/workflows/check-all.yml`) runs the fast tier on every pull request and
push to main, as a check for contributors. The merge gate stays local: before every merge, run
`bash scripts/check_all.sh --tier fast` with `FORBIDDEN_TERMS` supplied through the
environment (outside contributors without the vocabulary use `SOYEHT_SKIP_FORBIDDEN_TERMS=1`;
see `CONTRIBUTING.md`); after the merge `scripts/main_watch.py` runs the full tier on main through
`scripts/post_merge.py` and reverts a confirmed culprit (ADRs 0089 and 0092).
`scripts/check_all.sh` is the only list of gate steps; it runs them in sequence
and stops at the first failure. Record the results in the PR description. To
also scan PR history and the final title/body, pass
`--base FULL_BASE_OID --event-file PATH_TO_EVENT_JSON`. Without `--base`, the
ratchets compare with the merge-base of `origin/main` and `HEAD`, and fail when
it cannot be resolved; run `git fetch origin main` first. Keep the vocabulary
outside the repository. `.github/workflows/check-all.yml` only calls
`check_all.sh --tier fast`; add new steps to the script, never to a workflow. A change
to the gate scripts or the workflow runs the full tier (`gate_plan.py`). The hosted check runs what it can of
it and never the editor measurement on VM1 or the Android app (`NEVER_HOSTED` in `scripts/hosted_gate.py`), so
such a change still needs the local full tier.

The hosted check builds and tests a pushed head in parts at the same time: `gate checks`, `gate engine` and
`gate desktop` on Linux, `gate mac` and `gate mac-apps` on a Mac, each only when the change selects a step of it (`hosted_gate.py plan`;
run `uv run python scripts/hosted_gate.py plan` to see the parts of a checkout). The first part of a pull
request that fails stops the others. The engine's clippy (with and without the contract checks), build and
unit tests run on Linux, and on the Mac as well when the change holds engine code that differs on macOS
(`MACOS_ENGINE` in `scripts/gate_plan.py`). The end-to-end suites run on Linux only, so the TCC guard around them checks nothing
in the hosted check. The full gate on main runs them on macOS only without `--remote`: a remote run sends the
engine and the suites to the Linux host too, where the guard says that it skipped its sources. The Mac-only
run (below) is what checks them on macOS. `merge-gate` is green when
all of them are, `pr-text` runs the steps that read the title and body (`--pr-text only`), and `check-all` is the verdict on both. An
edit of the title or body runs only the cheap ones and never restarts or cancels `merge-gate`, so a
missing `Verification change:` or `Test growth allowance:` line is fixed by editing the body: no commit and no
rerun. The newest `check-all` of the head commit decides, once it is newer than the newest `pr-text`; an
earlier green one stays listed beside a later red one (ADR 0092, amendment of 2026-12-22, has the query).
`check-all (waiting for merge-gate)` means that the text passed and the gate has not ended. A pull request
into another branch than main stays there: its gate starts when its base becomes main, by hand or because the
branch below was merged and deleted. If it conflicts with main then, the push that resolves it starts the gate. A head that
never had a `merge-gate`, because it was pushed before the hosted check had this job (2026-12-22) or while
it conflicted with its base, would wait for ever: push, or close and reopen the pull request.

### Swift code on the hosted Macs

A change of Swift code gets there what the local gate leaves to the run after the merge
(`APPLE_AREAS` in `scripts/gate_plan.py` says what each directory selects): `gate mac` builds the engine programs and
runs the whole `swift test` of `apps/shared`, `gate mac-apps` the format check, the dictation tests and the Mac and
iPhone app builds, unsigned. A pull request into another branch than main gets these two and no other part,
compared with that branch; nothing reads them as a verdict, and they run again when its base becomes main. An
edit of the title or body never starts or stops them; a new push, a change of base, a merge or a close stops them.

The local full tier stays, and the Mac Studio line is a full alternative to the hosted Macs, not a fallback: a
change lands on whichever proof arrives first.
GitHub sometimes has no Mac to give for hours (ADR 0092, amendment of 2026-12-24).

```sh
gh pr checks NUMBER --watch                                   # waits; `gate mac` and `gate mac-apps` are the two
uv run python scripts/hosted_gate.py parts --run RUN          # one line per part: failed, stopped, or never ran
gh api repos/{owner}/{repo}/actions/jobs/JOB/logs | grep -E 'FAILED|✘| error: '   # what failed
gh run rerun RUN --failed                                     # when no runner took a part
```

`gh pr checks` prints `fail` also for a part that was stopped or never ran: `parts` tells them apart.
RUN and JOB are the two numbers of the link that `gh pr checks` prints; the braces are for `gh` to fill in.
`gh run view --log-failed` gives the same only when the whole run has ended. A part that never ran tested nothing, so the
run gives no verdict: `merge-gate` and `check-all` are skipped, and `parts-outcome` prints the command to rerun. The log of the job `plan` names every step left to the full tier, with the reason.

The compiled crates come from a cache that a push to main fills once a day and after a change of a lockfile
or of the toolchain; a pull request only restores it (ADR 0092, second amendment of 2026-12-22). A job that
compiles everything has found none: look at its `Restore the build cache` step. Deleting the caches
(`gh cache list`, `gh cache delete`) is safe: the next push to main fills them.

The editor performance proof is collected separately on VM1, from the same
checkout as the PR. Set `SOYEHT_EDITOR_METER_VM=1` and a locally configured
`SOYEHT_DEVELOPMENT_TEAM` in the VM (never commit either value), then run
`uv run python scripts/check_editor_performance.py --measure`. The command builds
and UI-tests a signed Release app three times; it does not run on the host.
The measurement app has its own bundle ID and does not replace a running Dev app.
Copy `.cache/editor-performance-vm.json` to the review checkout's `.cache`
before `check_all.sh`. Configure the VM's SSH address outside the repository
(for example, `SOYEHT_VM_SSH`), never in a script or report. The local gate
rejects a missing/Debug/slow report or one whose editor Mac, SoyehtClient,
protocol, or meter files changed. An engine-only commit can reuse a still-valid
report. Key and ordinary-scroll work each require median p95 < 8 ms across the
three runs; every run asserts real-screen text ink, aligned gutter, 240 typed
characters, movement, and at least 20 page changes. Page-load timing remains
diagnostic under #404; the old CPU bitmap stopwatch is gone.
The report prints the sample count for every p95. With 24 samples, p95 is the
second-highest observed value, not a strong population estimate; the gate uses
the median of three Release runs.

Install the tools listed in `docs/toolchains.md`. Build from the repository root:

```sh
cargo build --manifest-path engine/Cargo.toml --locked --workspace
uv run python scripts/install_dev.py
engine/target/debug/soyeht --profile dev status
engine/target/debug/soyeht --profile dev pane create --shell
engine/target/debug/soyeht --profile dev pane list
```

`scripts/install_dev.py` is macOS-only and signs every profile binary with the
machine's Apple Development identity and a stable `com.soyeht.next.dev.*`
identifier. This keeps macOS privacy grants attached across rebuilds. Without an
Apple Development identity, run the engine directly with `--data-dir` (see
`CONTRIBUTING.md`). When more than one Apple Development identity is available,
select one explicitly:

```sh
SOYEHT_DEVELOPMENT_SIGNING_IDENTITY="Apple Development: Your Name (TEAMID)" \
  uv run python scripts/install_dev.py
```

An engine from `cargo build` that is run as it is (not through the installer), or signed ad hoc or
with another identity, does not carry the Soyeht signature, so on macOS it cannot tell the Soyeht app
from any other program: it refuses to start or approve a pairing or revoke a device even for the signed app,
with `forbidden_role` ("This engine does not carry the Soyeht signature ...") and one
`engine.attestation_unavailable` line in its log. The answer to "Trust this folder?" is refused the same
way, and the app shows the engine's sentence; an app signed with another certificate than the engine is
refused too (reason `app_not_attested`). Install the engine with `scripts/install_dev.py`,
which signs it with the Apple Development identity above, to pair a phone.

The installer fails before copying a binary if it cannot establish and verify
the stable identifier, team identifier and designated requirement.

The installer creates only the `com.soyeht.next.dev.ptyd` and
`com.soyeht.next.dev.engine` services. Executables, database and logs live in
`~/Library/Application Support/Soyeht.next/dev/` (the production profile is
`~/Library/Application Support/Soyeht.next/` with port 8290; ADR 0112). Service files live in
`~/Library/LaunchAgents/`. The engine listens on loopback and tailnet addresses
(IPv4 and IPv6), port 8291. Loopback is always on. The engine looks for tailnet
addresses every two seconds and starts or stops their listeners in place, without
a restart (ADR 0078). While no tailnet listener runs, the log has an
`engine.tailnet_unreachable` event with the reason, `engine.status` and the pairing
result carry `reachability`, and the Mac shows “Not reachable from your devices”.
The query uses only local system interfaces, without calling another program.

`pane create --shell --cwd PATH` opens the shell in that directory and creates
the corresponding workspace when needed. The current directory is the default.
With `--harness ID` (an id of `harness list`) the terminal runs that harness
instead of a plain shell.
To repeat creation with the same identity, use `--idempotency-key KEY`.
Responses are JSON; errors go to stderr with a nonzero exit code.

```sh
engine/target/debug/soyeht --profile dev pane close ID
engine/target/debug/soyeht --profile dev device list
engine/target/debug/soyeht --profile dev device revoke ID --close-panes
```

`device revoke` works where the engine lets the person at the computer revoke, which is Linux
(contract 08, section 2.2). On a Mac it prints the engine's refusal: there the signed app revokes.

A pairing is started and approved in the Mac app, and only there: on macOS the engine accepts
`device.pair.start`, `device.pair.decide` and the revocation of another device only from the signed
app, so a shell or the CLI can neither open a pairing window nor approve a request, and the CLI has no
`device pair-start` (ADR 0163). A program that could open a window could put an approval prompt with a
device name of its own in front of the person.

To replace the new profile's binaries, stop those two services first.
This terminates that profile's shells. The installer refuses to replace
a service that remains loaded.

```sh
launchctl bootout "gui/$(id -u)/com.soyeht.next.dev.engine"
launchctl bootout "gui/$(id -u)/com.soyeht.next.dev.ptyd"
cargo build --manifest-path engine/Cargo.toml --locked --workspace
uv run python scripts/install_dev.py
```

To update only the engine and preserve shells, stop only
`com.soyeht.next.dev.engine`, build and run
`uv run python scripts/install_dev.py --component engine`. The supervisor remains
active and the engine adopts the same processes.

Tests may use `--data-dir PATH` to connect to a temporary installation.
The installer needs the built `soyeht` (the `cargo build --workspace` above makes it) and stops
with the command's own message when it fails. It writes no service file itself: it copies the signed programs and runs
`soyeht --profile dev service install` (ADR 0114, `docs/contracts/13-service-seam.md`). On a
runner without a graphical domain the seam loads the agents into the user's background domain
(`user/<uid>`) by itself; inspection and stop commands use whichever domain `service status`
found. None of these options accepts another profile or service name.

## The full gate after the merge, and the remote Linux host

`scripts/main_watch.py` is one pass of the continuous post-merge gate. It fetches
`origin/main`, runs `scripts/post_merge.py` once on the newest commit when main moved, and
writes `watch.json` in the health directory (the last processed commit, the result, the culprit,
any revert and the `chronic` flaky steps). `--dry-run` is the default; `--apply` pushes and merges the revert of a
confirmed culprit and the lowering of the quality baseline, and `--lower-baseline` only the latter. Run it from a loop or a timer with `FORBIDDEN_TERMS` in the environment
and `gh` authenticated; it holds a lock, so overlapping runs exit 75.

```sh
FORBIDDEN_TERMS=... uv run python scripts/main_watch.py --apply \
  --remote HOST --remote-root /path/to/soyeht
```

`--remote HOST --remote-root PATH` (also accepted by `post_merge.py`) runs the steps of the
areas engine, desktop, e2e and timing on HOST and the other full-tier steps (the Swift packages, the
Mac and iOS apps, the editor measurement, the dictation tests, the
`always` checks and the `gate_scripts` unit tests) on the local machine, at the same time as the remote ones
(the pre-merge gate does the same). Both halves are reported, so a failure in one does not hide one in the
other: the failing step of the first half is judged first and the other is judged next, never dropped. The
log gets the host's output after the run, under a `gate: output of HOST:` line, so that the lines of the two
halves are not mixed. When the host could not run the gate at all (ssh failed, its worktree is busy), the
local half is stopped, as that run is discarded. The interface with the host is this and nothing else:

- HOST is anything `ssh` accepts, with key authentication and no prompt (`ssh -o
  BatchMode=yes HOST ...`). `SOYEHT_REMOTE_SSH` replaces the `ssh -o BatchMode=yes` command
  (split on whitespace).
- PATH is a clone of this repository on the host, with `origin` pointing at the same remote.
  It needs `scripts/remote_gate.sh`; keep the clone on a recent main (`git pull`), because
  the script that runs is the one in the clone, while the gate that runs is the commit's.
- Each run is `ssh HOST bash -lc 'cd PATH || exit 2; [ -f scripts/remote_gate.sh ] || exit 2;
  bash scripts/remote_gate.sh --sha FULL_SHA --steps ID,ID,... [--base FULL_SHA]'`. A login
  shell, so the host's toolchain is on `PATH`.
- `remote_gate.sh` fetches `origin main` (and the commit itself when that does not reach it),
  checks the commit out in the persistent worktree `PATH/.cache/remote-gate/tree` (untracked
  files go, ignored ones such as `target/` stay, so builds are incremental) and runs
  `bash scripts/check_all.sh --tier full --only STEPS` there, with the per-step times in
  `PATH/.cache/remote-gate/timings.json`. Its output is the gate's output and its exit code is
  the gate's, so `check_all: FAILED step ID` reaches the log. Exit 2 means the host could not
  run the gate (no checkout, no script, the commit cannot be fetched); ssh's own exit 255 is
  the same. Neither records anything or reverts anything.
- PATH may start with `~`, which is the host's home (quote it on the command line). A host
  with no credential for the hosting service is fed by a push mirror; its git and other
  settings come from `PATH/.cache/remote-gate/gate.env` (docs/platforms.md, "A Linux gate host").
- `remote_gate.sh --print-timings` prints that timings file; `post_merge.py` merges it into
  the record of the run.
- The timing steps (the `timing` area: latency limits that a loaded machine trips, 243 ms against
  150 ms at a load of 60 to 140, 92 ms when quiet) run on the host with the other engine steps, so
  the quiet machine is the one that measures them; they are the engine's own cargo tests, built warm
  there for `engine:test`. Without `--remote` they run on this machine. A timing-sensitive step (the
  `timing` area and `editor-performance:rust`) records the load average of the host it ran on (`load` in
  the record; `local_load` is the Mac's, in every record, and `remote_gate.sh --print-load` is the host's).
  The one rerun of such a step that failed with a load over `LOAD_PER_CPU_LIMIT` (in
  `post_merge_hosts.py`; 1.0 per processor,
  `SOYEHT_LOAD_PER_CPU_LIMIT`) waits for the load of that host to drop. All the waiting of a run, the
  rerun and every probe of the culprit search together, shares `LOAD_WAIT_BUDGET_SECONDS` (30 minutes),
  and the ssh that reads the host's load times out after `LOAD_PROBE_TIMEOUT_SECONDS`. A pass is `flaky`
  as usual. The culprit search probes on the host the rerun used, waiting for it to be quiet before each
  probe. A host still busy when the budget is spent is inconclusive: a failed rerun is recorded `flaky`
  with that note (no culprit, the next pass measures again), and a probe that fails on a busy host (or one
  that turned busy) is skipped, so it gives candidates and reverts nothing. A probe that passes is
  good on any host, because load can only slow a step.
  The tradeoff: a regression that only the Mac shows in a `timing` step and that passes on Linux is
  not seen at all; the Linux host is the reference for a latency limit.
- The restricted vocabulary is not sent: the remote steps do not scan for it, and a
  placeholder satisfies the gate's check that it is set.
- One run at a time per clone (`post_merge.py` holds the lock). Set
  `SOYEHT_REMOTE_GATE_DIR` to move the state directory. The host needs the Rust toolchain,
  `uv`, `git` and whatever the e2e suites start; `scripts/check_engine_linux.sh` lists what
  the engine needs. On a host with Nix (NixOS) the script enters `scripts/linux-gate.nix`
  itself and needs none of that; `--slot NAME` adds a second persistent worktree
  (docs/platforms.md, "A Linux gate host").

### The Mac-only run

With `--remote`, macOS runs none of the engine's tests and none of the end-to-end suites, and the TCC guard
reads nothing. `post_merge.py --mac` runs on this Mac exactly those steps of the full tier: the `e2e` area (the
builds of the programs, the suites, and the TCC snapshot and check around them), `engine:clippy`,
`engine:clippy-contract-checks`, `engine:build` and `engine:test` (`post_merge_mac.py`; `check_all.sh` stays the
list of steps). The coordinator runs it once a day and on demand; an agent does not. It fetches
`origin/main` and takes the newest commit, or the one of `--sha`:

```sh
uv run python scripts/post_merge.py --mac --worktree ~/.cache/soyeht-post-merge
```

- It writes `mac.json` in the health directory, and keeps every run in `mac/<time>.<sha>.json` and `.log`. It
  touches no other record, so nothing is blamed, reverted or shown by the plan: read the failing steps
  (`failed_steps`) and the log. Exit codes: 0 passed, 1 a step failed, 2 it could not run (nothing is recorded),
  3 `unguarded` (no step failed, and the TCC guard could read neither of its sources), 75 another Mac-only run is in progress.
- A failed step does not hide the ones after it. Those that read what it makes (the suites after a failed
  build) do not run and are in `not_run`. Nothing is run again: `e2e:agents` is known to fail by chance on a
  busy machine, and `local_load` is the load at the end of the run.
- `unchecked` holds what the TCC guard could not read. The guard reads the TCC database (the terminal needs Full
  Disk Access) and the unified log; without one of them it passes on the other alone, and without both the
  result is `unguarded`, not a pass: nobody knows whether the suites asked for a permission.
- It has a lock and a worktree of its own (DIR with `-mac` after its name, or a temporary one without
  `--worktree`), so a run after a merge does not wait for it. The kept worktree holds a second `engine/target`.
- It needs no `FORBIDDEN_TERMS` when the vocabulary file is there: none of its steps scans, but `check_all.sh`
  asks for a vocabulary before any step.

### The pre-merge gate on the remote host

When the Mac is busy, the timing-sensitive engine tests fail and nothing merges. The same host
takes the Linux steps of the pre-merge gate: `scripts/gate_remote.py` stands in for
`bash scripts/check_all.sh --tier fast ...` and is opt-in (without a host it refuses to run; a
caller that sets none calls `check_all.sh` as before). Run it from the worktree to gate, with the
script of any checkout (a main checkout's, so that a pull request branched before it existed is
gated too); the gate that runs is the worktree's own `check_all.sh`.

```sh
cd WORKTREE && SOYEHT_REMOTE_HOST=HOST SOYEHT_REMOTE_ROOT=PATH SOYEHT_REMOTE_SLOT=slot1 \
  uv run python /path/to/scripts/gate_remote.py --tier fast [--only ID,ID] [--base FULL_OID] \
  [--event-file FILE] [--sequential]
```

The flags `--remote`, `--remote-root` and `--remote-slot` are the same settings. It takes the steps
`check_all.sh --tier T --list` names (the plan of the changed paths, and the full tier when the
gate scripts changed), sends those of the areas engine, desktop, e2e and timing to the host
through `remote_gate.sh` (the same split and the same host settings as `post_merge.py --remote`) and runs the rest here with
`check_all.sh --only`: the `always` checks, Swift, TypeScript and the Android core. The two halves run at the same time (`--sequential`
runs the host first and stops at its failure); when the host could not be reached or could not run the
gate, the Mac half is stopped, as the run counts for nothing. A step of either half that exits with
a code the gate also uses for "could not run" (2, for instance) is still a failed step: the step list
that says a step failed decides, not the number. The exit code is 0 when both pass, the failing half's code
otherwise, and 2 when the host could not be reached or could not run the gate; the output then says
which (`gate: cannot reach HOST over ssh ...`), and nothing counts as a pass.

- **The head of a pull request is on no remote the host reads** (the mirror refuses non-main
  refs). `gate_remote.py` asks the host whether it holds the commit (`remote_gate.sh --has SHA`,
  which fetches `origin main` first), and if not sends a git bundle of `BASE..HEAD` (the whole
  history when the host lacks the base) through the same ssh, to `PATH/.cache/remote-gate/`.
  `remote_gate.sh --bundle FILE` fetches the commit from it into a throwaway ref, checks it out
  in the worktree and removes the file and the ref; the local side removes the file again if the
  run never got that far.
- **`engine:test-changed`** tests the crates the plan names. The plan is computed here and
  reaches the host as `remote_gate.sh --engine-test-args '-p a -p b'`, which `check_all.sh` reads
  from `SOYEHT_GATE_ENGINE_TEST_ARGS` (a `--only` run has no plan of its own). Whenever
  `engine:test` or `engine:test-changed` is sent, `engine:build` goes with it, so a rerun of the
  test alone does not fail for want of the built programs.
- **`--remote-slot NAME`** gives the run its own worktree on the host (`tree-NAME`, with its own
  targets), so two gates run at once; without it the run uses `tree` and a second run finds it busy
  (exit 75, reported as exit 2).
- **Timings**: both halves go to one run in `$SOYEHT_GATE_TIMINGS` (default `.cache/gate-timings.json` of the worktree),
  tier `fast+remote:HOST`, the remote steps tagged with their `host`.
- **Linux only.** The engine and desktop compile, clippy and tests, and the e2e suites, run on the
  Linux host and nowhere else in this gate: there is no macOS `cfg` coverage in it, exactly as after
  the merge. The Mac half is the `always` checks, the Swift format and build, TypeScript and the Android
  core. The Windows lints (`engine:clippy-windows` and `desktop:clippy-windows`, the desktop's
  falling back to `cargo check` of the crates that need no C compiler) run on the host. The host has
  the target when `rustc --print target-libdir --target x86_64-pc-windows-msvc` holds a `libstd`,
  which holds with `rustup` (`rustup target add x86_64-pc-windows-msvc`) and without it (the Nix shell
  of `scripts/linux-gate.nix` lists the target). A step that checks less than its name says
  (no target, no C compiler for the engine and the cli) still passes, but it never passes quietly:
  it prints `check_all: SKIPPED STEP: REASON` (one line per step), keeps the reason as `skipped` in its entry
  of the timings (and so in the post-merge record), and the timings line at the end of the run lists
  the steps. A remote run repeats each `SKIPPED` line once as `WARNING: HOST ran with less than its
  steps name; ...` and names the steps in `gate_remote`'s result line. Without a C compiler for Windows the engine and the cli are not
  linted, and the desktop gets `cargo check` and no clippy; those lines say so on every run until the host has one.
- **A gate that checked nothing is not a pass.** It refuses (exit 2) when the worktree has uncommitted
  changes to tracked files (the host gates the commit, this machine would gate the working tree);
  it fails with exit 78 when the plan selects no step or `--only` names a step the plan lacks; and
  when both halves fail, a gate that could not run (an infrastructure code such as 2 or 78) is the exit code.
  Only the timings of a host run that happened are recorded.
- **Also after the merge.** `post_merge.py --remote` hands the commit's title and body (the squashed pull request
  text) to the local half as the `--event-file`, as the local run does, so a waived `Verification change:`
  is read on both; and a rerun of `engine:test` there also runs `engine:build`.
- `remote_gate.sh --bundle` only reads and removes a file named `gate-<12 hex>[-SLOT].bundle` (in
  `.cache/remote-gate/` or the checkout); a stale `refs/remote-gate/SLOT-*` of a killed run is removed at the next
  run of that slot.

### The parts of `post_merge.py`

`scripts/post_merge.py` is the command line and the order of a run. Its parts are modules of
`scripts/` named `post_merge_*`, so a change to any of them selects the `gate_scripts` area and
the full tier like a change to `post_merge.py`: `post_merge_gate.py` runs the gate on a commit
(here, or split with the remote host) and reads the failed step; `post_merge_hosts.py` holds the
remote host, a host's load and the wait budget; `post_merge_investigate.py` reruns a failing step,
decides a flake and runs the steps a failed run never reached; `post_merge_culprit.py` is the
search for the culprit commit; `post_merge_editor.py` is the editor measurement from VM1;
`post_merge_records.py` writes the records, the history of a `--force` rerun and the final
report; `post_merge_mac.py` is the Mac-only run; `post_merge_lengths.py` lists the functions over the length limit. Their unit tests are the `test_post_merge*.py` files (`test_post_merge_fixtures.py`
holds the stand-in gate and repository they share).

### The health directory, flaky steps and the flake ledger

Everything the post-merge scripts write lives in one health directory: `<sha>.json` and `<sha>.log`
per run, `latest.json`, `last_green.json`, `watch.json`, `flakes.json`, `long_functions.json`. It is `--health-dir`, else
`$SOYEHT_MAIN_HEALTH_DIR`, else `.cache/main-health` of the main checkout. `main_health_dir` in
`scripts/gate_base.py` is the only place that resolves it, and `gate_plan.py` uses it too, so the fast
plan reads the directory the operator writes. Set `SOYEHT_MAIN_HEALTH_DIR` for the operator scripts
and for any gate run that should print the warning. The plan prints `WARNING: main is RED ...` when
`latest.json` says `fail`, `NOTE: main is FLAKY ...` when it says `flaky`, and `NOTE: the post-merge gate failed ... the host, its
environment or a flaky step` when it says `host`.

A red step is also run on the last green main (the control run, with the steps it reads from earlier in the
run; once more when it fails). A step that fails there both times is the host's or the environment's: the
record's result is `host`, `control` in it names the commit, no culprit is searched and nothing is
reverted. `main_watch.py` exits 1 and leaves the pass open, so `post_merge.py` runs that head again
after `HOST_RETRY_SECONDS` (30 minutes), or at once with `--force`; fix the environment first. A control
that cannot run blames nobody either, and the note lists the commits since. The result is `host` too when
the control passes and the search ends at a commit that cannot reach the failing step (ADR 0092): the
record keeps that commit under `cleared`, and the host's load in `load_after_search` (a
timing-sensitive step also has `load`, from before its rerun). Before a commit is named, the step runs
once more on the commit before it and then on it (`recheck` in the record): a failure before it is `host`
too, a pass on it is `flaky` (both keep the commit under `suspect`), and a run that says nothing leaves
the commit under `candidates`. `main_watch.py` treats a recorded `culprit` without that `recheck` as a
candidate: it reverts nothing and names the command that runs the gate again.

A step that fails and passes when run again on the same commit is `flaky` and blames nobody. The gate
stops at its first failure, so `post_merge.py` then runs the steps the failed run never reached and
records that they passed (`the steps after it ran and passed`), or that they could not run and are
unverified. A later step that fails is judged in its turn: rerun once, then the culprit search.
Every flake (`flaky_steps` of the record) is added to `flakes.json` (`step`, `sha`, `load`, `date`,
`kind`: `passed-on-rerun`, `inconclusive` or `failed-on-green`, with the runs in order). `watch.json` lists as `chronic`
every step with 2 or more flakes in the last 10 runs. A chronic step is fixed (a deterministic wait,
a retry loop like the capture cadence test's), never skipped.

### The editor measurement and a warm worktree

`post_merge.py` runs the gate in a worktree of its own, which has no
`.cache/editor-performance-vm.json`, the VM1 report. Pass the report with
`--editor-meter REPORT` (or `SOYEHT_EDITOR_METER`, also read by `main_watch.py`): it is copied into
the run's worktree before the gate. The report is valid for as long as the editor files it
measured are unchanged (`check_editor_performance.editor_tree_hash`).

Without a valid report for the commit, `editor-performance:check` fails with "missing ..." or
"editor paths changed; measure this editor version again on VM1". That is not a red main:

- the steps after the check still run (the gate stops at its first failure), and if one fails the
  run is red as usual;
- otherwise the run is recorded as `needs-measurement` with the `editor_tree_hash` to measure, in
  the health record and in `watch.json`, and the exit code is 4 (`main_watch.py` and
  `post_merge.py`). No culprit is searched and nothing is reverted;
- measure that editor version on VM1 (above), then run the watch again with `--editor-meter`: a
  commit recorded as `needs-measurement` runs again only when the report carries its hash;
- the Rust half of the editor check is its own engine step, `editor-performance:rust`, which runs
  before the check (so a missing report does not hide it) and, with `--remote`, on the Linux host;
- a measured latency at or over 8 ms on a matching hash stays red, and its culprit search treats a
  commit whose probe fails as stale or missing as skipped, not blamed.

`--worktree DIR` (or `SOYEHT_POST_MERGE_WORKTREE`) keeps one worktree between runs, so a run does not
build the Rust crates from cold. Each run checks the commit out there with
`git checkout --detach --force` and cleans it with `git clean -fdx`, keeping `engine/target`,
`apps/desktop/target`, `.cache/apple-packages` and `.cache/editor-performance-vm.json`; the culprit
search checks out its probes in the same directory. The Swift `.build` directories and Xcode's
derived data (`.cache/mac-derived`, `.cache/ios-derived`) are cleaned, not kept: SwiftPM's and
Xcode's incremental builds miss cross-module changes across checkouts and leave stale objects
("Undefined symbols" in `swift test`), while cargo's targets are safe to reuse.

DIR is the script's own. It is created on the first run, with a marker in its git directory, and
only a worktree with that marker is reused: the main checkout (or a path inside it), the checkout
the script runs from, a worktree you made yourself and any other directory are refused with exit 2,
and nothing in them is touched. A relative DIR is resolved against the working directory. A
worktree that cannot be prepared (a killed git left an `index.lock`, which the next run removes, or
a damaged one) is removed and created again. Never share it, or its target directories, with a
worktree you build in. Without the option each run uses a temporary worktree and removes it.

```sh
FORBIDDEN_TERMS=... uv run python scripts/main_watch.py --apply \
  --worktree ~/.cache/soyeht-post-merge --editor-meter /path/to/editor-performance-vm.json
```

## Measuring memory

`scripts/measure_memory.py` starts a disposable supervisor and engine (plain child processes, its own
data directory, never the service manager) and drives them through the real socket: an idle engine,
idle shells, panes that print `--lines` lines each, a client replaying every pane, `--cycles` rounds
of closing and opening panes again, conversations with a scripted agent, large files opened in the
editor, and an outage of the engine while shells print. After each phase it records the resident
set and, on macOS, the physical footprint of both programs. Memory that keeps growing across the
cycles is a leak; the figure after the restart is what the same state costs when nothing was
retained.

```sh
(cd engine && cargo build --release -p soyeht-cli -p soyeht-engine -p soyeht-ptyd -p soyeht-mcp -p soyeht-acp)
uv run python scripts/measure_memory.py --cycles 10 --report /tmp/memory.json
```

Run it on the base and on the change with the same arguments, on a quiet host, and compare the two
reports.

`scripts/compare_stalls.sh MAIN_TREE BRANCH_TREE` compares what two builds made people wait: ten
minutes of ordinary use (`engine/soyeht-engine/tests/stall_session.rs`) on both at the same time.

## Local quality ratchet

Once per machine, with network access, install the pinned copy/paste detector
with `npm ci --prefix scripts/quality --ignore-scripts` and the Rust unused-
dependency scanner with
`cargo install cargo-machete --version 0.9.2 --locked`. In a fresh worktree the
gate restores jscpd 4.3.0 from `scripts/quality/package-lock.json` with
`npm ci --offline`, using only the local npm cache. It finds `cargo-machete` on
`PATH` or in `$CARGO_HOME/bin` (default `~/.cargo/bin`). When a tool is absent or
has another version, the gate fails and prints the install command; it never
downloads a package. Periphery is optional and is reported as `SKIPPED` when
unavailable, not as a passing check.

The engine and shared Swift scans include tests. The Mac and iOS apps currently
have no Swift test directories, so their scans cover `Sources`; add any future
test targets to the scanner when they are created.

Enable the versioned fast pre-push hook with
`git config core.hooksPath .githooks`. It runs
`uv run python scripts/forbidden_terms.py --pre-push` (AI attribution and, when
available, restricted terms) and `uv run python scripts/check_quality.py`, not
the merge gate. The fast tier, `bash scripts/check_all.sh --tier fast`, remains
a manual pre-merge requirement.

No measurement may be above `scripts/quality_baseline.json`. More
clones or duplicated lines, a file growing past its cap, more loose literals in
a file fail as regressions. Engine and desktop-client production code may contain no
`unwrap`/`expect`/`panic!` calls at all: `engine_production_panics` is fixed
at 0, and no reason can raise it. Crate `tests/` and `benches/`, inline
`#[cfg(test)]`/`#[cfg(all(test, ...))]` items, and modules declared
`#[cfg(test)] mod x;` (with their submodules) are test code and are not counted.
A measurement below the baseline passes and is printed; a pull request does not
have to edit the baseline for it (ADR 0221). `main_watch.py --apply`, or
`--lower-baseline` in a dry run that reverts nothing, lowers the file after the
merge to what the full run on main measured, through a pull request of its own,
and says in the `baseline` field of `watch.json` what it did: `planned` (neither
switch), `merged`, `open` (opened and not merged), `skipped` or `failed`, with the
reason. None of these changes the exit code of the watch. An `open` one may be
merged only while `origin/main` is still the commit it was made for; once main has
moved, never merge it: the watch closes it when it makes the next one. A measured path
that is not there, and a central count that falls to 0 without the change writing
it, still fail.
Existing files above 800 lines have individual caps equal to their measured
lines; new files above 800 lines fail. A generated output (`Generated from contracts/`
on its first line) is not counted.

Raising any other baseline entry above its value at the merge-base with `origin/main`
is a relaxation. Each one needs a written reason in
`scripts/quality_baseline_justifications.json`, keyed as the failure message
prints it, for the exact new value:
`{"oversized_files.engine/x.rs": {"value": 900, "reason": "..."}}`. Give
reviewers the output of `uv run python scripts/review_report.py BASE_COMMIT`; it
marks every relaxation with a red indicator and shows its reason.
