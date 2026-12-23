#!/usr/bin/env bash
# cargo test --workspace for the CI jobs on GitHub's shared runners (called in the folder tracetium/).
# --no-fail-fast: one run lists every failing test. A test that measures wall-clock time can lose its time slot on a
# shared machine: the timing_* tests (Q-304) are not run here – they need a quiet machine – and up to 12 other failing
# tests run ONCE more, alone (--exact, --test-threads=1); the step passes only when all of them pass then. A real
# regression fails both times, and every retried test is named in a warning. More failures, a crash without test names
# or a compile error fail at once.
set -uo pipefail
tmp="${RUNNER_TEMP:-/tmp}"
cargo test --workspace --no-run || exit 1
df -h . | tail -1
cargo test --workspace --no-fail-fast -- --skip timing_ 2>&1 | tee "$tmp/test.log"; rc=${PIPESTATUS[0]}
[ "$rc" = 0 ] && exit 0
# libtest prints "failures:" twice per binary (output, then the names) – keep only the last list before "test result:"
awk '/^failures:\r?$/ {f = 1; n = 0; delete b; next}
     /^test result: FAILED/ {if (f) for (i = 1; i <= n; i++) print b[i]; f = 0; next}
     f && /^    [^ ]+\r?$/ {sub(/\r$/, ""); sub(/^ +/, ""); b[++n] = $0}' "$tmp/test.log" | sort -u > "$tmp/failed.txt"
n=$(wc -l < "$tmp/failed.txt")
if [ "$n" -lt 1 ] || [ "$n" -gt 12 ]; then
  echo "::error title=tests::$n failing tests named – no retry"; head -n 40 "$tmp/failed.txt"; exit "$rc"
fi
while IFS= read -r t; do echo "::warning title=test retried alone::$t"; done < "$tmp/failed.txt"
# shellcheck disable=SC2046
cargo test --workspace --no-fail-fast -- --exact --test-threads=1 $(cat "$tmp/failed.txt") 2>&1 | tee "$tmp/test-retry.log"
exit "${PIPESTATUS[0]}"
