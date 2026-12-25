#!/usr/bin/env bash
# Runs ten minutes of ordinary use on two builds of the engine at the same time and on the same disk
# (engine/soyeht-engine/tests/stall_session.rs, ADR 0227), and prints what each made people wait.
#
#   scripts/compare_stalls.sh MAIN_TREE BRANCH_TREE
#
# Both trees need the test. Each is built before either starts, in its own target directory (or in
# $STALLS_TARGET/main and $STALLS_TARGET/branch). SOYEHT_SESSION_SECONDS sets another length.
set -euo pipefail

[ $# -eq 2 ] || { echo "usage: $0 MAIN_TREE BRANCH_TREE" >&2; exit 2; }
names=(main branch)
trees=("$1" "$2")

target() { echo "${STALLS_TARGET:+$STALLS_TARGET/${names[$1]}}"; }

in_tree() {
  local which=$1; shift
  local folder; folder=$(target "$which")
  (cd "${trees[$which]}/engine" && env ${folder:+CARGO_TARGET_DIR="$folder"} "$@")
}

for which in 0 1; do
  in_tree "$which" cargo build --release --workspace --bins --features soyeht-engine/test-hooks
  in_tree "$which" cargo test --release -p soyeht-engine --features soyeht-engine/test-hooks \
    --test stall_session --no-run
done

results=$(mktemp -d)
running=()
for which in 0 1; do
  in_tree "$which" cargo test --release -p soyeht-engine --features soyeht-engine/test-hooks \
    --test stall_session -- --ignored --nocapture > "$results/${names[$which]}.log" 2>&1 &
  running+=($!)
done
failed=0
for run in "${running[@]}"; do wait "$run" || failed=1; done

for which in 0 1; do
  echo "== ${names[$which]} ($(git -C "${trees[$which]}" rev-parse --short HEAD 2>/dev/null || echo "no commit"))"
  grep -E '^(SESSION|LOG|test result|error)|panicked' "$results/${names[$which]}.log" || true
done
echo "whole logs: $results"
exit "$failed"
