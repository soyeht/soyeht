#!/bin/bash
# The single list of merge-gate steps. CI workflows call this script and keep
# no step list of their own (scripts/test_gate_workflows.py enforces it).
#
#   check_all.sh [--tier fast|full] [--only STEP_ID[,STEP_ID...]] [--pr-text only|skip]
#                [--merged] [--list] [scanner arguments]
#
# Every step is one `step AREA TIERS ID command...` line (ADR 0089):
#   AREA   always | gate_scripts | engine | protocol_vectors | desktop | swift | swift_client
#          | swift_vectors | swift_format | watch_app | dictation | mac_app | ios_app | android_core | android_app | typescript | e2e | editor_perf | timing
#   TIERS  both  runs in the fast and the full tier
#          full  runs only in the full tier
#          fast  runs only in the fast tier (a cheaper stand-in for a full step)
# The full tier (the default) runs every `both` and `full` step, as it always did. The
# fast tier, which runs before a merge, is cheap (a few minutes on a warm cache): the
# `always` steps plus format, lint, a build and the tests of the `both` and `fast` steps of
# the areas that scripts/gate_plan.py selects from the changed paths. Those tests are the unit
# tests of the engine and Swift, the whole `cargo test` of the desktop, and the e2e suites
# when the change reaches the engine's programs. The tests that read a shared vector file also run:
# the Swift ones and the `protocol-vectors` program (`swift_vectors`, for a vector file or a change to
# the shared package), and the integration tests of `soyeht-protocol` (`protocol_vectors`). So do the
# rule tests that only read the sources (`engine:source-rules`, `desktop:source-rules`). The other
# engine integration tests, the other Swift tests, the Mac and iOS app builds, the editor measurement
# and the timing tests are `full` steps. The unit tests of the gate scripts are the `gate_scripts` area: a change under
# scripts/, contracts/*.py or .githooks/ selects it (and the full tier runs it). The full
# tier runs on main after the merge
# (scripts/post_merge.py, scripts/main_watch.py), on a remote Linux host for the areas
# that run there (--remote, scripts/remote_gate.sh). A fast step that stands in for a
# full one is named `<full id>-changed`, `<full id>-fast` or `<full id>-build`
# (test_gate_list.py checks that). A change to the scripts that run the gate upgrades a
# fast run to the full tier. `--pr-text only` runs the steps whose result depends on the text of
# the pull request (`pr_text_steps`) and `--pr-text skip` every other step of the tier, so that the
# hosted check judges an edited title or body without a build (ADR 0092, amendment). `--merged` says that the
# commit has landed: `hardening:function-length` reports and does not fail (scripts/post_merge_lengths.py). The
# post-merge run passes it, and a fast run refuses it. Never give it by hand before a merge: a full run would
# pass with a function that the gate must refuse. Exit codes: 64 bad usage, 70 unknown tier in a step,
# 71 unknown area in a step, 78 --only names no step.
set -euo pipefail

repo_root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$repo_root"

tier=full
only=""
pr_text=""
list=0
base=""
merged=""
gate_args=()
while (($#)); do
    case "$1" in
        --tier) tier="${2:?--tier needs fast or full}"; shift 2 ;;
        --tier=*) tier="${1#--tier=}"; shift ;;
        --only) only="${2:?--only needs a step id}"; shift 2 ;;
        --pr-text) pr_text="${2:?--pr-text needs only or skip}"; shift 2 ;;
        --pr-text=*) pr_text="${1#--pr-text=}"; : "${pr_text:?--pr-text needs only or skip}"; shift ;;
        --list) list=1; shift ;;
        --merged) merged=1; shift ;;
        --base) base="${2:?--base needs a commit}"; gate_args+=("$1" "$2"); shift 2 ;;
        --base=*) base="${1#--base=}"; gate_args+=("$1"); shift ;;
        *) gate_args+=("$1"); shift ;;
    esac
done
case "$tier" in fast | full) ;; *) echo "check_all: --tier must be fast or full" >&2; exit 64 ;; esac
if [[ -n "$merged" && "$tier" == fast ]]; then echo "check_all: --merged is for the full tier, after the merge" >&2; exit 64; fi
# The steps that read the pull request's title or body. They alone receive the scanner arguments
# (`"$@"`, with the `--event-file`); every other step gets at most the base (test_gate_list.py).
pr_text_steps="forbidden-terms:scan hardening:verification-not-weakened hardening:test-growth"
case "$pr_text" in
    "" | skip) ;;
    only)
        [[ -z "$only" ]] || { echo "check_all: --pr-text only and --only exclude each other" >&2; exit 64; }
        only="${pr_text_steps// /,}"
        ;;
    *) echo "check_all: --pr-text must be only or skip" >&2; exit 64 ;;
esac
known_areas=" always gate_scripts engine protocol_vectors desktop swift swift_client swift_vectors swift_format watch_app dictation mac_app ios_app android_core android_app typescript e2e editor_perf timing "
set -- ${gate_args[@]+"${gate_args[@]}"}
# A contributor without the vocabulary sets SOYEHT_SKIP_FORBIDDEN_TERMS=1: the scan prints
# that it was skipped (scripts/forbidden_terms.py), the run is recorded as not merge-grade, and
# a maintainer runs the real scan before the merge. Supplied terms always mean a real scan.
# A run that leaves the scan to `--pr-text only` needs no vocabulary and says so at the end.
skipped_vocabulary=0
if ((!list)) && [[ "$pr_text" != skip ]]; then
    # `forbidden_terms.py --print-source` says env, file or none (never the terms) and fails when
    # a required list is missing, so a list in the vocabulary file counts as the real thing.
    vocabulary_source=$(uv run python scripts/forbidden_terms.py --print-source) || exit 1
    if [[ "$vocabulary_source" == none ]]; then
        if [[ "${SOYEHT_SKIP_FORBIDDEN_TERMS:-}" == 1 ]]; then
            skipped_vocabulary=1
        else
            echo "check_all: provide the restricted vocabulary through the environment or its file (outside contributors: SOYEHT_SKIP_FORBIDDEN_TERMS=1, see CONTRIBUTING.md)" >&2
            exit 1
        fi
    fi
fi

# A shared, content-addressed compile cache: safe across worktrees, unlike a shared
# target directory. Incremental crates are not cached, so the gate turns them off.
if [[ -z "${RUSTC_WRAPPER:-}" ]] && command -v sccache >/dev/null 2>&1; then
    export RUSTC_WRAPPER=sccache
    if [[ "$(uname)" == Darwin ]]; then
        export SCCACHE_DIR="${SCCACHE_DIR:-$HOME/Library/Caches/soyeht-sccache}"
    else
        export SCCACHE_DIR="${SCCACHE_DIR:-${XDG_CACHE_HOME:-$HOME/.cache}/soyeht-sccache}"
    fi
    export CARGO_INCREMENTAL="${CARGO_INCREMENTAL:-0}"
    # A broken cache must not fail every cargo step: build without it. (--show-stats starts
    # the server when it is not running; --start-server fails when it already runs.)
    if ((!list)) && ! sccache --show-stats >/dev/null 2>&1; then
        echo 'check_all: warning: sccache does not start; building without it' >&2
        unset RUSTC_WRAPPER SCCACHE_DIR
    fi
fi

# Per-step wall times: each step appends a line; the EXIT trap writes the JSON.
timings_out="${SOYEHT_GATE_TIMINGS:-$repo_root/.cache/gate-timings.json}"
step_log="$(mktemp "${TMPDIR:-/tmp}/soyeht-gate-steps.XXXXXX")"
# What a step says it did not check (`skip_note`).
skip_file="$(mktemp "${TMPDIR:-/tmp}/soyeht-gate-skips.XXXXXX")"
current_step=""
GATE_AREAS="always gate_scripts engine protocol_vectors desktop swift swift_client swift_vectors swift_format watch_app dictation mac_app ios_app android_core android_app typescript e2e editor_perf timing"
# The engine crates `engine:test-changed` tests. The plan sets them from the changed paths; a
# `--only` run has no plan, so a caller that ran the plan elsewhere (scripts/gate_remote.py, whose
# remote half is a `--only` run) hands the result over.
GATE_ENGINE_TEST_ARGS="${SOYEHT_GATE_ENGINE_TEST_ARGS:---workspace}"
matched=0

finish() {
    local code=$?
    trap - EXIT
    if [[ -s "$step_log" ]]; then
        local label="$tier"
        [[ -z "$only" ]] || label="only:$only"
        [[ "$pr_text" != skip ]] || label="$label+pr-text-skipped"
        ((!skipped_vocabulary)) || label="$label+vocabulary-skipped"
        uv run python scripts/gate_timings.py finalize --steps "$step_log" \
            --tier "$label" --exit-code "$code" \
            --areas "$GATE_AREAS" --out "$timings_out" || echo 'check_all: could not write the timings' >&2
    fi
    rm -f "$step_log" "$skip_file"
    if [[ "${RUSTC_WRAPPER:-}" == sccache && $code -eq 0 ]] && ((!list)); then
        sccache --show-stats 2>/dev/null | grep -E '^(Compile requests|Cache hits  |Cache misses  )' || true
    fi
    exit "$code"
}
trap finish EXIT

now() { perl -MTime::HiRes=time -e 'printf "%.2f\n", time' 2>/dev/null || date +%s; }

area_selected() {
    local area="$1"
    [[ "$area" == always || " $GATE_AREAS " == *" $area "* ]]
}

should_run() {
    local area="$1" tiers="$2" id="$3"
    case "$tiers" in
        both | full | fast) ;;
        *) echo "check_all: unknown tiers '$tiers' for $id" >&2; exit 70 ;;
    esac
    if [[ "$known_areas" != *" $area "* ]]; then
        echo "check_all: unknown area '$area' for $id" >&2
        exit 71
    fi
    if [[ "$pr_text" == skip && " $pr_text_steps " == *" $id "* ]]; then
        return 1
    fi
    if [[ -n "$only" ]]; then
        [[ ",$only," == *",$id,"* ]]
        return
    fi
    case "$tiers" in
        full) [[ "$tier" == full ]] || return 1 ;;
        fast) [[ "$tier" == fast ]] || return 1 ;;
    esac
    area_selected "$area"
}

# step AREA TIERS ID command...
# The command runs with errexit off (it is the left side of `||`), so a function that runs
# several commands must chain them with `&&` or check each one; the last status is the step's.
step() {
    local area="$1" tiers="$2" id="$3"
    shift 3
    should_run "$area" "$tiers" "$id" || return 0
    matched=1
    if ((list)); then
        printf '%-11s %-5s %s\n' "$area" "$tiers" "$id"
        return 0
    fi
    echo "check_all: [$area] $id"
    local started status=0 skipped
    started="$(now)"
    current_step="$id"
    : >"$skip_file"
    "$@" || status=$?
    skipped="$(tr '\n\t' '  ' <"$skip_file")"
    skipped="${skipped%; }"
    printf '%s\t%s\t%s\t%s\t%s\n' "$id" "$area" "$(perl -e 'printf "%.2f", $ARGV[1] - $ARGV[0]' "$started" "$(now)")" "$status" "$skipped" >>"$step_log"
    if ((status)); then
        echo "check_all: FAILED step $id (area $area, exit $status)" >&2
        exit "$status"
    fi
}

# A step that checks less than its name says (a missing toolchain, a missing compiler) says so:
# the line (the only one that starts with `check_all: SKIPPED`, which the remote gate looks for),
# the step's entry in the timings and the summary of the timings at the end name it, so that a step
# that passed without checking cannot be taken for one that checked.
skip_note() {
    echo "check_all: SKIPPED $current_step: $1"
    printf '%s; ' "$1" >>"$skip_file"
}

in_dir() {
    local directory="$1"
    shift
    (cd "$directory" && "$@")
}

run_exact_rust_test() {
    local expected="$1"
    shift
    "$@" 2>&1 | uv run python "$repo_root/scripts/require_one_rust_test.py" "$expected"
}

# Whether the compiler can build the standard library's crates for Windows. It asks `rustc` for the
# target's library directory, so it works with `rustup` (which adds the target) and without it (a
# toolchain from Nix lists the target in scripts/linux-gate.nix, and has no `rustup` at all).
windows_target_installed() {
    local libdir
    libdir="$(rustc --print target-libdir --target x86_64-pc-windows-msvc 2>/dev/null)" || return 1
    compgen -G "$libdir/libstd-*.rlib" >/dev/null
}

skip_without_windows_target() {
    skip_note 'the Rust target x86_64-pc-windows-msvc is not installed, so nothing was linted for Windows (rustup: run `rustup target add x86_64-pc-windows-msvc`; Nix: list it in scripts/linux-gate.nix)'
}

# Windows-only code has no host build here, so lint it for the Windows target.
lint_windows() {
    if ! windows_target_installed; then
        skip_without_windows_target
        return 0
    fi
    local packages=(-p soyeht-platform -p soyeht-process -p soyeht-ptyd -p soyeht-mcp -p soyeht-service)
    if windows_c_compiler; then
        packages+=(-p soyeht-engine -p soyeht-cli)
    else
        skip_note 'the engine and the cli were not linted for Windows: their SQLite and tree-sitter build scripts need a C compiler that targets Windows (clang-cl with the Windows SDK, for instance through cargo-xwin)'
    fi
    cargo clippy --locked --target x86_64-pc-windows-msvc "${packages[@]}" --all-targets -- -D warnings
}

# The desktop builds for Windows on a host with no Windows session, as the engine's Windows lint
# does. A whole-workspace check needs a C compiler for Windows: GPUI builds stacker, whose build
# script fails without one. So the crates whose dependencies need no C compiler are checked, and
# the whole workspace is linted when the host can build C for Windows.
lint_desktop_windows() {
    if ! windows_target_installed; then
        skip_without_windows_target
        return 0
    fi
    if windows_c_compiler; then
        cargo clippy --locked --target x86_64-pc-windows-msvc --workspace --all-targets -- -D warnings
    else
        skip_note 'only the desktop crates that need no C compiler were checked for Windows, and without clippy; stacker needs a C compiler that targets Windows (clang-cl with the Windows SDK, for instance through cargo-xwin)'
        cargo check --locked --target x86_64-pc-windows-msvc --all-targets \
            -p soyeht-client -p soyeht-webview -p ztracing -p wayland-protocols-plasma
    fi
}

# Whether the C compiler the `cc` crate would pick can build for Windows. The engine's
# dependencies compile C, and a host without a Windows sysroot fails in their build scripts.
windows_c_compiler() {
    local compiler="${CC_x86_64_pc_windows_msvc:-${TARGET_CC:-${CC:-cc}}}"
    printf '#include <stdlib.h>\n' |
        $compiler --target=x86_64-pc-windows-msvc -fsyntax-only -x c - >/dev/null 2>&1
}

# The engine's contract checks (ADR 0090) are on in every build and test run of the gate, so
# each engine test and end-to-end run also checks the events and results against the contract.
# A changed-crates run turns them on whenever it tests the engine crate.
engine_test_changed() {
    local features=()
    case " $GATE_ENGINE_TEST_ARGS " in
        *" --workspace "* | *" -p soyeht-engine "*) features=(--features soyeht-engine/contract-checks) ;;
    esac
    # shellcheck disable=SC2086
    cargo test --locked $GATE_ENGINE_TEST_ARGS ${features[@]+"${features[@]}"} "$@"
}

capture_test() {
    local test="$1"
    run_exact_rust_test "$test" cargo test --locked -p soyeht-engine "$test" \
        -- --ignored --exact --nocapture --test-threads=1
}

GATE_UPGRADE=""
if [[ -z "$only" ]]; then
    # The plan comes first in the log. A base that cannot be resolved stops the gate.
    # SOYEHT_GATE_FILES_FROM names a file of changed paths (for tests); git is not read then.
    plan_env="$(uv run python scripts/gate_plan.py --tier "$tier" --format shell ${base:+--base "$base"} ${SOYEHT_GATE_FILES_FROM:+--files-from "$SOYEHT_GATE_FILES_FROM"})"
    eval "$plan_env"
    if [[ "$tier" == fast && -n "$GATE_UPGRADE" ]]; then
        echo "check_all: the gate scripts changed ($GATE_UPGRADE); a partial run cannot vouch for them, running the full tier" >&2
        tier=full
        plan_env="$(uv run python scripts/gate_plan.py --tier full --format shell)"
        eval "$plan_env"
    fi
fi

# Optional scanner arguments cover the exact PR base and final title/body.
step always both forbidden-terms:unit uv run python -m unittest discover -s scripts -p 'test_forbidden_terms.py'
step always both forbidden-terms:scan uv run python scripts/forbidden_terms.py "$@"
unset FORBIDDEN_TERMS

step always both hardening:unit uv run python -m unittest discover -s scripts -p 'test_hardening_gate.py'
step always both growth-gate:unit uv run python -m unittest discover -s scripts -p 'test_growth_gate.py'
step gate_scripts both gate-list:unit uv run python -m unittest discover -s scripts -p 'test_gate_list.py'
step gate_scripts both gate-workflows:unit uv run python -m unittest discover -s scripts -p 'test_gate_workflows.py'
step always both gate-plan:unit uv run python -m unittest discover -s scripts -p 'test_gate_plan.py'
step always both gate-plan-macos:unit uv run python -m unittest discover -s scripts -p 'test_gate_plan_macos.py'
step always both gate-plan-apple:unit uv run python -m unittest discover -s scripts -p 'test_gate_plan_apple.py'
# Reads the sources of every client for the shared vector files, so any change can break it.
step always both gate-vectors:unit uv run python -m unittest discover -s scripts -p 'test_gate_vectors.py'
step gate_scripts both hosted-gate:unit uv run python -m unittest discover -s scripts -p 'test_hosted_gate.py'
step gate_scripts both gate-timings:unit uv run python -m unittest discover -s scripts -p 'test_gate_timings.py'
step gate_scripts both post-merge:unit uv run python -m unittest discover -s scripts -p 'test_post_merge.py'
step gate_scripts both post-merge-editor:unit uv run python -m unittest discover -s scripts -p 'test_post_merge_editor.py'
step gate_scripts both post-merge-flakes:unit uv run python -m unittest discover -s scripts -p 'test_post_merge_flakes.py'
step gate_scripts both post-merge-remote:unit uv run python -m unittest discover -s scripts -p 'test_post_merge_remote.py'
step gate_scripts both post-merge-halves:unit uv run python -m unittest discover -s scripts -p 'test_post_merge_halves.py'
step gate_scripts both post-merge-load:unit uv run python -m unittest discover -s scripts -p 'test_post_merge_load.py'
step gate_scripts both post-merge-waiver:unit uv run python -m unittest discover -s scripts -p 'test_post_merge_waiver.py'
step gate_scripts both post-merge-prerequisites:unit uv run python -m unittest discover -s scripts -p 'test_post_merge_prerequisites.py'
step gate_scripts both post-merge-control:unit uv run python -m unittest discover -s scripts -p 'test_post_merge_control.py'
step gate_scripts both post-merge-lengths:unit uv run python -m unittest discover -s scripts -p 'test_post_merge_lengths.py'
step gate_scripts both post-merge-mac:unit uv run python -m unittest discover -s scripts -p 'test_post_merge_mac.py'
step gate_scripts both e2e-swift-client:unit uv run python -m unittest discover -s scripts -p 'test_e2e_swift_client.py'
# Reads every Rust and Swift test for one that starts the engine programs without an empty home.
step always both e2e-package-fetch:unit uv run python -m unittest discover -s scripts -p 'test_e2e_package_fetch.py'
step gate_scripts both e2e-real-harnesses:unit uv run python -m unittest discover -s scripts -p 'test_e2e_real_harnesses.py'
step gate_scripts both e2e-real-terminal-messaging:unit uv run python -m unittest discover -s scripts -p 'test_e2e_real_terminal_messaging.py'
step gate_scripts both main-watch:unit uv run python -m unittest discover -s scripts -p 'test_main_watch.py'
step gate_scripts both main-watch-baseline:unit uv run python -m unittest discover -s scripts -p 'test_main_watch_baseline.py'
step always both require-one-rust-test:unit uv run python -m unittest discover -s scripts -p 'test_require_one_rust_test.py'
# Without --base, the ratchets compare with the merge-base of origin/main and
# HEAD and stop the gate when it cannot be resolved.
step always both hardening:no-sql-outside-store uv run python scripts/hardening_gate.py check-no-sql-outside-store ${base:+--base "$base"}
step always both hardening:no-panic-in-production uv run python scripts/hardening_gate.py check-no-panic-in-production ${base:+--base "$base"}
step always both hardening:verification-not-weakened uv run python scripts/hardening_gate.py check-verification-not-weakened "$@"
step always both hardening:function-length uv run python scripts/hardening_gate.py check-function-length ${merged:+--report} ${base:+--base "$base"}
step always both hardening:test-growth uv run python scripts/growth_gate.py "$@"
step gate_scripts both quality:unit uv run python -m unittest discover -s scripts -p 'test_check_quality.py'
step gate_scripts both quality-ratchet:unit uv run python -m unittest discover -s scripts -p 'test_quality_ratchet.py'
step always both pane-interior:unit uv run python -m unittest discover -s scripts -p 'test_check_pane_interior.py'
step always both floating-surfaces:unit uv run python -m unittest discover -s scripts -p 'test_check_floating_surfaces.py'
step always both floating-surfaces:check uv run python scripts/check_floating_surfaces.py
step always both swallowed-errors:unit uv run python -m unittest discover -s scripts -p 'test_check_swallowed_errors.py'
step always both wire-names:unit uv run python -m unittest discover -s scripts -p 'test_check_wire_names.py'
step always both wire-names:check uv run python scripts/check_wire_names.py
step always both no-test-backdoors:unit uv run python -m unittest discover -s scripts -p 'test_check_no_test_backdoors.py'
step always both no-test-backdoors:check uv run python scripts/check_no_test_backdoors.py
step always both repo-files:unit uv run python -m unittest discover -s scripts -p 'test_check_repo_files.py'
# Like the ratchets, it compares with the merge-base unless --base is passed.
step always both repo-files:check uv run python scripts/check_repo_files.py ${base:+--base "$base"}
step always both doc-names:unit uv run python -m unittest discover -s scripts -p 'test_check_doc_names.py'
step always both doc-names:check uv run python scripts/check_doc_names.py
step always both layers:unit uv run python -m unittest discover -s scripts -p 'test_check_layers.py'
step always both layers:check uv run python scripts/check_layers.py
step always both quality:check uv run python scripts/check_quality.py
step always both dead-pub:unit uv run python -m unittest discover -s scripts -p 'test_check_dead_pub.py'
step always both dead-pub:check uv run python scripts/check_dead_pub.py
step always both e2e:unit uv run python -m unittest discover -s scripts -p 'test_e2e_platform.py'
step always both dead-public-swift:unit uv run python -m unittest discover -s scripts -p 'test_check_dead_public_swift.py'
step always both dead-public-swift:check uv run python scripts/check_dead_public_swift.py
step always both logging:unit uv run python -m unittest discover -s scripts -p 'test_check_logging.py'
step always both logging:check uv run python scripts/check_logging.py
step always both desktop-tokens:unit uv run python -m unittest discover -s scripts -p 'test_check_desktop_tokens.py'
step always both desktop-tokens:check uv run python scripts/check_desktop_tokens.py
step always both event-literals:unit uv run python -m unittest discover -s scripts -p 'test_check_event_literals.py'
step always both event-literals:check uv run python scripts/check_event_literals.py
step always both params-reads:unit uv run python -m unittest discover -s scripts -p 'test_check_params_reads.py'
step always both params-reads:check uv run python scripts/check_params_reads.py
step always both legacy-isolation:unit uv run python -m unittest discover -s scripts -p 'test_check_legacy_isolation.py'
step always both legacy-isolation:check uv run python scripts/check_legacy_isolation.py
step always both xcode-project-ids:unit uv run python -m unittest discover -s scripts -p 'test_check_xcode_project_ids.py'
step always both xcode-project-ids:check uv run python scripts/check_xcode_project_ids.py

step always both contracts:generate-check uv run python contracts/generate.py --check
step always both contracts:unit uv run python -m unittest discover -s contracts -p 'test_*.py'
step always both install-dev:unit uv run python -m unittest discover -s scripts -p 'test_install_dev.py'
step always both release:unit uv run python -m unittest discover -s scripts -p 'test_release.py'
step always both release-manifest:unit uv run python -m unittest discover -s scripts -p 'test_release_manifest.py'
step always both release-flow:unit uv run python -m unittest discover -s scripts -p 'test_release_flow.py'
step always both release-prepare:unit uv run python -m unittest discover -s scripts -p 'test_release_prepare.py'
step always both changelog:unit uv run python -m unittest discover -s scripts -p 'test_changelog.py'
step always both package-linux:unit uv run python -m unittest discover -s scripts -p 'test_package_linux.py'
step always both package-mac:unit uv run python -m unittest discover -s scripts -p 'test_package_mac.py'
step always both package-ios:unit uv run python -m unittest discover -s scripts -p 'test_package_ios.py'
step always both release-identity:unit uv run python -m unittest discover -s scripts -p 'test_release_identity.py'
step always both package-windows:unit uv run python -m unittest discover -s scripts -p 'test_package_windows.py'
step always both release:check uv run python scripts/release.py check
step always both third-party-notices:unit uv run python -m unittest discover -s scripts -p 'test_third_party_notices.py'
step always both third-party-notices:check uv run python scripts/third_party_notices.py check --fetch
step always both agent-precheck:unit uv run python -m unittest discover -s scripts -p 'test_agent_precheck.py'

step engine both engine:fmt in_dir engine cargo fmt --all --check
step engine both engine:clippy in_dir engine cargo clippy --locked --workspace --all-targets -- -D warnings
# A shipping build checks nothing against the contract; lint it and the checked one.
step engine both engine:clippy-contract-checks in_dir engine cargo clippy --locked --workspace --all-targets --features soyeht-engine/contract-checks -- -D warnings
# The engine is built with the checks on (ADR 0090), so the tests that start it and the
# end-to-end runs also check its events and results against the contract. The engine with the
# test hooks (ADR 0091) is its own program, which only the suites and the Swift tests start.
build_product_programs() {
    in_dir engine cargo build --locked --workspace --features soyeht-engine/contract-checks
}
build_test_engine() {
    in_dir engine cargo build --locked -p soyeht-engine --features test-hooks,contract-checks --bin soyeht-engine-test
}
build_engine_programs() {
    build_product_programs && build_test_engine
}
step engine both engine:build build_product_programs
# Integration tests (the crates' tests/ directories, which start sibling binaries) run here only.
step engine full engine:test in_dir engine cargo test --locked --workspace --features soyeht-engine/contract-checks
# Unit tests (src/ of libraries and binaries) of the changed crates and their reverse dependencies.
step engine fast engine:test-changed in_dir engine engine_test_changed --lib --bins
# The integration tests of `soyeht-protocol` that read a vector file, which `--lib --bins` leaves out: the
# crate is pure, so they build and run in seconds. The other crates' `tests/` run after the merge.
protocol_vector_tests() {
    # shellcheck disable=SC2046
    cargo test --locked -p soyeht-protocol $(uv run python "$repo_root/scripts/gate_vectors.py" protocol-tests)
}
step protocol_vectors fast engine:test-fast in_dir engine protocol_vector_tests
# The rule tests of the `tests/` directories that only read the sources and assert a rule (no process
# starts, no engine runs, no timing): the standard `canonicalize`, the TCP listeners and the external
# commands run outside the bounded runner. They run in well under a second once built. The `--lib --bins`
# run above leaves `tests/` out, so a change that breaks one of them was found only after the merge.
# The rules scan every crate of the engine (and, for the listeners, the desktop's crates), so any change
# to either area can break one: the engine step runs all three, and the desktop step the one that
# reads the desktop. They are the area's, not `always`: a change to the docs or the Swift code cannot
# break them and need not build the engine. A new rule test of this kind is added here.
engine_source_rules() {
    cargo test --locked -p soyeht-platform --test canonical_paths --test tcp_listeners &&
        cargo test --locked -p soyeht-engine --features soyeht-engine/contract-checks --test blocking_io_rule
}
desktop_source_rules() {
    cargo test --locked -p soyeht-platform --test tcp_listeners
}
step engine both engine:source-rules in_dir engine engine_source_rules
step desktop both desktop:source-rules in_dir engine desktop_source_rules
# The shipping configuration has the checks off: the one test that says an unchecked build
# validates nothing runs without the feature, as the timing steps below do.
step engine both engine:test-unchecked in_dir engine run_exact_rust_test \
    model::tests::without_the_checks_nothing_is_validated \
    cargo test --locked -p soyeht-engine --lib model::tests::without_the_checks_nothing_is_validated -- --exact
step engine both engine:clippy-windows in_dir engine lint_windows
# Security tests (docs/security-testing.md): seeded fuzz targets for everything that reads bytes a
# peer chose, and attacks against a running engine that assert the exact refusal. They need the
# programs of `engine:build`. The long fuzz run gives each target SOYEHT_FUZZ_LONG_SECONDS.
security_fuzz() {
    cargo test --locked -p soyeht-protocol -p soyeht-platform -p soyeht-web -p soyeht-ptyd --test fuzz &&
        cargo test --locked -p soyeht-engine --features soyeht-engine/contract-checks --lib containment_fuzz
}
security_attacks() {
    cargo test --locked -p soyeht-engine --features soyeht-engine/contract-checks --test runtime attack_ &&
        cargo test --locked -p soyeht-vcs --test hostile_repository
}
# The seed is one number per commit (scripts/gate_fuzz_seed.py), or the SOYEHT_GATE_FUZZ_SEED the
# post-merge gate passes: the seed of the main commit it checks, so the rerun and the culprit search
# over older commits replay the run that failed. An explicit SOYEHT_FUZZ_SEED wins, to replay a crash
# by hand. Only this step reads the gate's variable: `security_fuzz` keeps its fixed cases.
security_fuzz_long() {
    local seconds="${SOYEHT_FUZZ_LONG_SECONDS:-30}" seed="${SOYEHT_FUZZ_SEED:-${SOYEHT_GATE_FUZZ_SEED:-}}"
    if [[ -z "$seed" ]]; then
        seed="$(cd "$repo_root" && uv run python scripts/gate_fuzz_seed.py)" || return
    fi
    echo "security:fuzz-long: SOYEHT_FUZZ_SEED=$seed SOYEHT_FUZZ_SECONDS=$seconds"
    # The crates of the first run are built in release, where the fuzz is fastest. The engine's own
    # library tests would build the whole engine again in release, so they run in the debug build.
    SOYEHT_FUZZ_SEED="$seed" SOYEHT_FUZZ_SECONDS="$seconds" cargo test --locked --release \
        -p soyeht-protocol -p soyeht-platform -p soyeht-web -p soyeht-ptyd --test fuzz -- --test-threads 4 &&
        SOYEHT_FUZZ_SEED="$seed" SOYEHT_FUZZ_SECONDS="$seconds" cargo test --locked -p soyeht-engine \
            --features soyeht-engine/contract-checks --lib containment_fuzz -- --test-threads 2
}
step engine both security:fuzz in_dir engine security_fuzz
step engine both security:attacks in_dir engine security_attacks
step engine full security:fuzz-long in_dir engine security_fuzz_long
step timing full engine:timing-frame-dense in_dir engine capture_test \
    terminal_capture::tests::frame_dense_worker_headroom_reports_queue_pressure_and_time_coverage
step timing full engine:timing-capture-cadence in_dir engine capture_test \
    terminal_capture::tests::capture_cadence_measurement_uses_ten_paired_noisy_samples

step desktop both desktop:fmt in_dir apps/desktop cargo fmt --all --check
step desktop both desktop:clippy in_dir apps/desktop cargo clippy --locked --workspace --all-targets -- -D warnings
# Windows-only code has no host build here either: check the desktop for the Windows target.
step desktop both desktop:clippy-windows in_dir apps/desktop lint_desktop_windows
# The design-audit tools (`dev-tools`) are not in the shipping build: lint and test them too.
step desktop both desktop:clippy-all-features in_dir apps/desktop cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
# The whole test run, `tests/` directories included: they drive the client against a scripted
# engine in seconds and start no sibling binary.
step desktop both desktop:test in_dir apps/desktop cargo test --locked --workspace --all-features
# The client's fetch of an avatar package from the real test engine: its test does nothing without the
# programs, so the run above passes it without having run it. This one builds the programs and runs it,
# and passes only when it printed that it fetched the package.
package_fetch_e2e() {
    build_engine_programs && uv run python scripts/e2e_package_fetch.py
}
step desktop both desktop:e2e-package-fetch package_fetch_e2e

step always both tcc-guard:unit uv run python -m unittest discover -s scripts -p 'test_tcc_guard.py'
# The engine programs that the suites start must be the shipped build, and every `cargo test` of
# the engine workspace (engine:test, engine:test-changed, engine:test-unchecked and the timing
# steps, all above) links target/debug/soyeht-engine from the library with the test-hooks feature
# on (the engine lists itself as a development dependency). So these two builds come after every
# one of them and just before the suites: the product programs without the hooks (the contract
# checks stay on, ADR 0090), then the engine with the test hooks (ADR 0091), which the editor
# acceptance starts. No product build has it.
step e2e both engine:build-product build_product_programs
step e2e both engine:build-test-engine build_test_engine
step e2e both e2e:tcc-snapshot uv run python scripts/tcc_guard.py snapshot .cache/tcc-guard.json
step e2e both e2e:core uv run python scripts/e2e.py --report .cache/e2e.json
step e2e both e2e:agents uv run python scripts/e2e_agents.py --report .cache/e2e-agents.json
step e2e both e2e:tasks uv run python scripts/e2e_tasks.py --report .cache/e2e-tasks.json
step e2e both e2e:editor uv run python scripts/e2e_editor.py --report .cache/e2e-editor.json
step e2e both e2e:web uv run python scripts/e2e_web.py --report .cache/e2e-web.json
step e2e both e2e:writing uv run python scripts/e2e_writing.py --report .cache/e2e-writing.json
step e2e both e2e:move uv run python scripts/e2e_move.py --report .cache/e2e-move.json
# The Swift client's integration test against the engine just built: a change to the engine can
# break it with every Rust test green, and the full `swift test` runs only after the merge. It sits
# between the TCC snapshot and its check, has an area of its own, which the engine selects too (the Mac
# runs it, the Linux host has no Swift) and builds the programs itself, so it also holds when the e2e steps ran on another host.
# The paired device's test starts the engine with the test hooks and the fake agent, so it builds
# the same programs as `swift:engine-binaries`.
swift_client_fast() {
    build_engine_programs && uv run python scripts/e2e_swift_client.py
}
step swift_client fast swift:test-shared-fast swift_client_fast
if [[ "${SOYEHT_REAL_ACP:-}" == 1 ]]; then
    step e2e full e2e:real-acp uv run python scripts/e2e_real_acp.py --report .cache/e2e-real-acp.json
    step e2e full e2e:real-agent-messaging uv run python scripts/e2e_real_agent_messaging.py --report .cache/e2e-real-agent-messaging.json
    step e2e full e2e:real-harnesses uv run python scripts/e2e_real_harnesses.py --report .cache/e2e-real-harnesses.json
fi
# Real harness programs in terminal panes with a stand-in model: it spends no account, so the Linux
# gate host runs it (`remote_gate.sh` opts in). Never on macOS: nothing there keeps the programs off
# the network, and some look for a keychain in the scratch home they are given.
terminal_messaging() {
    if [[ "$(uname)" != Linux ]]; then
        skip_note 'no harness ran in a terminal pane: only Linux can limit them to the loopback address'
    elif [[ "${SOYEHT_TERMINAL_RIG:-}" != 1 ]]; then
        skip_note 'no harness ran in a terminal pane: set SOYEHT_TERMINAL_RIG=1 to let this host fetch and run them'
    else
        uv run python scripts/e2e_real_terminal_messaging.py --install --require stand-in \
            --require-loopback --report .cache/e2e-terminal-messaging.json
    fi
}
step e2e full e2e:terminal-messaging terminal_messaging
step e2e both e2e:tcc-check uv run python scripts/tcc_guard.py check .cache/tcc-guard.json

step swift full swift:check-swift bash scripts/check_swift.sh
step always both mac-text-fonts:unit uv run python -m unittest discover -s scripts -p 'test_check_mac_text_fonts.py'
step always both mac-text-fonts:check uv run python scripts/check_mac_text_fonts.py
step always both mac-environment:unit uv run python -m unittest discover -s scripts -p 'test_check_mac_environment.py'
step always both mac-environment:check uv run python scripts/check_mac_environment.py
step always both mac-identifier-text:unit uv run python -m unittest discover -s scripts -p 'test_check_mac_identifier_text.py'
step always both mac-identifier-text:check uv run python scripts/check_mac_identifier_text.py
step always both mac-path-fields:unit uv run python -m unittest discover -s scripts -p 'test_check_mac_path_fields.py'
step always both mac-path-fields:check uv run python scripts/check_mac_path_fields.py
step always both mac-questions:unit uv run python -m unittest discover -s scripts -p 'test_check_mac_questions.py'
step always both mac-questions:check uv run python scripts/check_mac_questions.py
step always both mac-view-colors:unit uv run python -m unittest discover -s scripts -p 'test_check_mac_view_colors.py'
step always both mac-view-colors:check uv run python scripts/check_mac_view_colors.py
step always both representable-updates:unit uv run python -m unittest discover -s scripts -p 'test_check_representable_updates.py'
step always both representable-updates:check uv run python scripts/check_representable_updates.py
step swift_format both swift:format-lint swift format lint --strict --recursive apps/shared/Sources apps/shared/Tests apps/dictation/Sources apps/dictation/Tests apps/mac/Sources apps/ios/Sources
# EngineConnectionTests and PhoneConnectionTests launch the engine binaries from engine/target,
# so the Swift tests need them built (with the contract checks on, like every engine build), the
# engine with the test hooks included: PhoneConnectionTests starts it. When the e2e steps run on
# another host, nothing else here rebuilds it, and an old one fails a protocol change.
step swift full swift:engine-binaries build_engine_programs
step swift full swift:test-shared swift test --package-path apps/shared
# The fast stand-in compiles the shared package without running its tests.
step swift fast swift:test-shared-build swift build --package-path apps/shared
# The four targets a watch app links (the avatar, the voice, the relay rules and the theme), and the watch app, for the watchOS SDK, in both
# slices a watch runs, `arm64` and `arm64_32`. The Mac and iOS builds never compile them for a
# watch, so an AppKit or Speech import there would pass every other step.
step watch_app both swift:watchos-build bash scripts/check_watchos.sh
# The part of `swift:test-shared` that reads `contracts/vectors/`: the rules every client passes, which a
# change to a vector file or to the shared package can break with every Rust test green, and the
# `protocol-vectors` program of contracts/swift. The filter is the test files that the vector scan finds
# (scripts/gate_vectors.py), so a new vector test is in it, and a run that matches too few tests fails.
swift_vector_tests() {
    bash scripts/check_swift.sh --vectors && uv run python scripts/gate_vectors.py swift-test
}
step swift_vectors fast swift:test-shared-changed swift_vector_tests
step dictation full swift:test-dictation swift test --package-path apps/dictation
step mac_app full mac-app:build bash scripts/check_mac.sh
step always both editor-performance:unit uv run python -m unittest discover -s scripts -p 'test_check_editor_performance.py'
# The Rust half of the editor check is an engine step: the post-merge run sends it to the quiet
# Linux host when one is given, because a loaded host trips its latency limits (ADR 0092).
step engine full editor-performance:rust uv run python scripts/check_editor_performance.py --rust
step editor_perf full editor-performance:check uv run python scripts/check_editor_performance.py
step ios_app full ios-app:build bash scripts/check_ios.sh
# The core of the Android app reuses the desktop client: it is formatted, linted and tested on the host
# whenever the client or what it builds on changes, so that breakage shows before the merge (ADR 0134).
step android_core both android-core:fmt in_dir apps/android cargo fmt --all --check
step android_core both android-core:clippy in_dir apps/android cargo clippy --locked --all-targets -- -D warnings
step android_core both android-core:test in_dir apps/android cargo test --locked
step android_app full android-app:build bash scripts/check_android.sh
step android_app full android-app:test bash scripts/check_android.sh --test

step typescript both typescript:install in_dir contracts/typescript npm ci --ignore-scripts
step typescript both typescript:check in_dir contracts/typescript npm run check
step typescript both typescript:test in_dir contracts/typescript npm test
if [[ -n "$only" && $matched -eq 0 ]]; then
    echo "check_all: no step with id $only" >&2
    exit 78
fi
if ((!list)); then
    if ((skipped_vocabulary)); then
        echo "check_all: passed (tier $tier; vocabulary scan SKIPPED, not merge-grade)"
    elif [[ "$pr_text" == skip ]]; then
        echo "check_all: passed (tier $tier; without the steps that read the pull request text: $pr_text_steps)"
    else
        echo "check_all: passed (tier $tier)"
    fi
fi
