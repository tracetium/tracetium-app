#!/usr/bin/env bash
# cargo test --workspace for the CI jobs on GitHub's shared runners (called in the folder tracetium/).
#   ci_cargo_test.sh           every test except timing_* – the required check
#   ci_cargo_test.sh timing    only the timing_* tests (Q-304, Q-516), one at a time – timing.yml, not a required check
# --no-fail-fast: one run lists every failing test. A test that measures wall-clock time can lose its time slot on a
# shared machine: the timing_* tests have their own run, and up to 12 failing tests run again, alone (--exact,
# --test-threads=1): once, a timing_* test up to twice. The step passes only when all of them pass then. A real
# regression fails every time, and every retried test is named in a warning. More failures, a crash without test names
# or a compile error fail at once.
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
cargo test --workspace --no-run || exit 1
df -h . | tail -1
cargo test --workspace --no-fail-fast -- "${select[@]}" 2>&1 | tee "$tmp/test.log"; rc=${PIPESTATUS[0]}
if [ "$rc" = 0 ]; then
  # a filter that matches nothing passes too
  grep -qE '^test result: ok\. [1-9]' "$tmp/test.log" || { echo "::error title=tests::no test ran"; exit 1; }
  exit 0
fi
failed "$tmp/test.log" > "$tmp/failed.txt"
n=$(wc -l < "$tmp/failed.txt")
if [ "$n" -lt 1 ] || [ "$n" -gt 12 ]; then
  echo "::error title=tests::$n failing tests named – no retry"; head -n 40 "$tmp/failed.txt"; exit "$rc"
fi
for ((k = 1; k <= retries; k++)); do
  while IFS= read -r t; do echo "::warning title=test retried alone::$t"; done < "$tmp/failed.txt"
  # shellcheck disable=SC2046
  cargo test --workspace --no-fail-fast -- --exact --test-threads=1 $(cat "$tmp/failed.txt") 2>&1 | tee "$tmp/test-retry.log"
  rc=${PIPESTATUS[0]}
  [ "$rc" = 0 ] && exit 0
  failed "$tmp/test-retry.log" > "$tmp/failed.txt"
  [ -s "$tmp/failed.txt" ] || exit "$rc"   # a crash without test names
done
exit "$rc"
