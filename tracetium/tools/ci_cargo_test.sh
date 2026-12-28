#!/usr/bin/env bash
# cargo test --workspace for the CI jobs on GitHub's shared runners (called in the folder tracetium/).
#   ci_cargo_test.sh           every test except timing_* – the required check
#   ci_cargo_test.sh timing    only the timing_* tests (Q-304, Q-516), one at a time – timing.yml, not a required check
# --no-fail-fast: one run lists every failing test. A test that measures wall-clock time can lose its time slot on a
# shared machine: the timing_* tests have their own run, and up to 12 failing tests run again, alone (--exact,
# --test-threads=1): once, a timing_* test up to twice. The step passes only when all of them pass then. A real
# regression fails every time, and every retried test is named in a warning. More failures, a failed target without the
# names of its tests (a crashed test program, a failed doctest) or a compile error fail at once
# (test_ci_cargo_test.py).
set -uo pipefail
tmp="${RUNNER_TEMP:-/tmp}"
case "${1:-}" in
  "") select=(--skip timing_); retries=1 ;;
  timing) select=(--test-threads=1 timing_); retries=2 ;;
  *) echo "usage: ci_cargo_test.sh [timing]"; exit 2 ;;
esac
# the names of the failing tests of a log: libtest prints "failures:" twice per binary (output, then the names) – keep
# only the last list before "test result:"
failed() {
  awk '/^failures:\r?$/ {f = 1; n = 0; delete b; next}
       /^test result: FAILED/ {if (f) for (i = 1; i <= n; i++) print b[i]; f = 0; next}
       f && /^    [^ ]+\r?$/ {sub(/\r$/, ""); sub(/^ +/, ""); b[++n] = $0}' "$1" | sort -u
}
# Did every failed target of a log name every failed test? cargo ends with "error: <n> target(s) failed:" and a list. A
# crashed test program names none, a doctest has a name the retry cannot run, and the retry would hide both. A program
# may also crash after its results: cargo writes "process didn't exit successfully" for a crash, not for a failed test.
all_named() {
  ! grep -qa "process didn't exit successfully" "$1" &&
  awk '/^error: [0-9]+ targets? failed:/ {targets += $2}
       /^failures:\r?$/ {f = 1; n = 0; next}
       /^test result: FAILED/ {results++; if (match($0, /[0-9]+ failed/)) bad += substr($0, RSTART) - n; f = 0; next}
       f && /^    [^ ]+\r?$/ {n++}
       END {exit !(targets > 0 && targets == results && bad == 0)}' "$1"
}
cargo test --workspace --no-run || exit 1
df -h . | tail -1
log="$tmp/test.log"
cargo test --workspace --no-fail-fast -- "${select[@]}" 2>&1 | tee "$log"; rc=${PIPESTATUS[0]}
if [ "$rc" = 0 ]; then
  # a filter that matches nothing passes too
  grep -qE '^test result: ok\. [1-9]' "$log" || { echo "::error title=tests::no test ran"; exit 1; }
  exit 0
fi
for ((k = 1; k <= retries; k++)); do
  if ! all_named "$log"; then
    echo "::error title=tests::a test program crashed or a doctest failed – no retry"
    grep -aE "process didn't exit successfully|^error: |^    \`-p " "$log" | head -n 40; exit "$rc"
  fi
  failed "$log" > "$tmp/failed.txt"
  n=$(wc -l < "$tmp/failed.txt")
  if [ "$n" -lt 1 ] || [ "$n" -gt 12 ]; then
    echo "::error title=tests::$n failing tests named – no retry"; head -n 40 "$tmp/failed.txt"; exit "$rc"
  fi
  while IFS= read -r t; do echo "::warning title=test retried alone::$t"; done < "$tmp/failed.txt"
  log="$tmp/test-retry$k.log"
  # shellcheck disable=SC2046
  cargo test --workspace --no-fail-fast -- --exact --test-threads=1 $(cat "$tmp/failed.txt") 2>&1 | tee "$log"
  rc=${PIPESTATUS[0]}
  [ "$rc" = 0 ] && exit 0
done
exit "$rc"
