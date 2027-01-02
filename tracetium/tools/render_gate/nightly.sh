#!/bin/sh
# Local nightly of the render gate (Q-227 phase 6): sheet + board inventory of a local corpus, compared with a stored
# baseline by nightly.py. Counts only on stdout and in the report; the corpus and the per-file details stay local.
#
# Environment:
#   TR_GATE_CORPUS     folder with the corpus (*.SchDoc / *.SchLib / *.IntLib / *.PcbDoc)        required
#   TR_GATE_CORPUS_VAR name of the environment variable the two test binaries read the corpus folder from  required
#   TR_GATE_SHEET_BIN  sheet inventory test binary (static build of tests/inventory_corpus.rs)    required
#   TR_GATE_BOARD_BIN  board inventory test binary (static build of tests/board_inventory_corpus.rs) required
#   TR_GATE_BASELINE   BASELINE.json written by `nightly.py baseline`                             required
#   TR_GATE_OUT        output folder (counts, details, report)                                   required
#   TR_GATE_STATUS     optional STATUS file whose `render_gate:` line is replaced (or appended)
#   TR_GATE_INJECT     optional row key that gets one injected silent object (dry run of the RED path)
# Exit: 0 GREEN, 1 RED, 2 missing input / no rows.
set -u
HERE="$(cd "$(dirname "$0")" && pwd)"
for v in TR_GATE_CORPUS TR_GATE_CORPUS_VAR TR_GATE_SHEET_BIN TR_GATE_BOARD_BIN TR_GATE_BASELINE TR_GATE_OUT; do
    eval "val=\${$v:-}"
    if [ -z "$val" ]; then echo "render_gate nightly: $v is not set" >&2; exit 2; fi
done
mkdir -p "$TR_GATE_OUT"
DATE="$(date -u +%Y-%m-%dT%H:%MZ)"
DAY="$(date -u +%Y-%m-%d)"
# A test binary exits non-zero when its own assertion fails (e.g. a silent sheet object): its counts are still printed
# before the assertion, so the run goes on and the gate decides. A program that died in the middle leaves an output
# without its end: nightly.py finds that and answers RED, whatever the exit code printed here is.
env "$TR_GATE_CORPUS_VAR=$TR_GATE_CORPUS" TR_LOCAL_REPORT="$TR_GATE_OUT/sheet_details.txt" "$TR_GATE_SHEET_BIN" --nocapture \
    > "$TR_GATE_OUT/sheet_counts.txt" 2>&1
echo "sheet inventory exit $?"
env "$TR_GATE_CORPUS_VAR=$TR_GATE_CORPUS" TR_LOCAL_REPORT="$TR_GATE_OUT/board_details.txt" "$TR_GATE_BOARD_BIN" --nocapture \
    > "$TR_GATE_OUT/board_counts.txt" 2>&1
echo "board inventory exit $?"
set -- report --sheet "$TR_GATE_OUT/sheet_counts.txt" --board "$TR_GATE_OUT/board_counts.txt" \
    --baseline "$TR_GATE_BASELINE" --out "$TR_GATE_OUT/nightly_$DAY.md" --json "$TR_GATE_OUT/counts.json" --date "$DATE"
[ -n "${TR_GATE_STATUS:-}" ] && set -- "$@" --status "$TR_GATE_STATUS"
[ -n "${TR_GATE_INJECT:-}" ] && set -- "$@" --inject-silent "$TR_GATE_INJECT"
python3 "$HERE/nightly.py" "$@"
