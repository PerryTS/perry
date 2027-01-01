#!/usr/bin/env bash
# The parse-then-churn layout-state gate (#7647): an end-to-end check that every record the eager
# JSON materialiser builds keeps its children alive across collections. A materialiser that forgets
# to finalize a record's layout state is not seen by unit tests that build objects by hand.
#
# scripts/gc/gc_parse_churn_layout_check.py holds the verdict and rejects a run that was not checked
# or did not collect. No `|| true` and no pipe stands between it and this script's exit status.
#
# Usage: scripts/gc/gc_parse_churn_layout_gate.sh [path-to-perry]
#   The runtime archives next to <perry> (or in PERRY_RUNTIME_DIR) must be current; they come from
#   the *-static wrapper crates.

set -euo pipefail
REPO_ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
PERRY_BIN="${1:-$REPO_ROOT/target/release/perry}"
if [[ ! -x "$PERRY_BIN" ]]; then
  echo "FAIL: no perry binary at $PERRY_BIN" >&2
  exit 1
fi
PERRY_BIN="$(cd "$(dirname "$PERRY_BIN")" && pwd)/$(basename "$PERRY_BIN")"
export PERRY_RUNTIME_DIR="${PERRY_RUNTIME_DIR:-$(dirname "$PERRY_BIN")}"
export PERRY_NO_AUTO_OPTIMIZE=1

FIXTURE="$REPO_ROOT/tests/fixtures/scripts/gc_parse_churn_layout_state.ts"
if [[ ! -f "$FIXTURE" ]]; then
  echo "FAIL: fixture not found at $FIXTURE" >&2
  exit 1
fi

# Keep the gate's expected record count in sync with the fixture by reading
# it out, rather than hand-copying the number into this script (and letting
# it silently drift the next time someone retunes the fixture).
RECORDS="$(grep -oE '^const RECORDS = [0-9]+;' "$FIXTURE" | grep -oE '[0-9]+')"
if [[ -z "$RECORDS" ]]; then
  echo "FAIL: could not read 'const RECORDS = N;' out of $FIXTURE" >&2
  exit 1
fi

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

echo "== compiling $FIXTURE (records=$RECORDS) =="
"$PERRY_BIN" compile "$FIXTURE" -o "$WORK/fixture" >/dev/null

# run_fixture <PERRY_JSON_TAPE> <name>: a small heap limit, both heap checkers.
run_fixture() {
  set +e
  PERRY_JSON_TAPE="$1" PHEAP_VERIFY=1 PHEAP_POISON=1 PHEAP_EXIT_REPORT=1 \
  PERRY_GC_HEAP_LIMIT="${PERRY_GC_HEAP_LIMIT:-8}" \
    "$WORK/fixture" >"$WORK/$2.stdout" 2>"$WORK/$2.stderr"
  RC=$?
  set -e
}

echo "== running with PERRY_JSON_TAPE=1 (what the eager run is compared with) =="
run_fixture 1 lazy
echo "== running with PERRY_JSON_TAPE=0 under PHEAP_VERIFY and PHEAP_POISON =="
run_fixture 0 eager

echo "-- stdout --"
cat "$WORK/eager.stdout"
echo "-- stderr (tail) --"
tail -20 "$WORK/eager.stderr"
echo "-- exit code: $RC --"

python3 "$REPO_ROOT/scripts/gc/gc_parse_churn_layout_check.py" \
  --exit-code "$RC" \
  --stdout "$WORK/eager.stdout" \
  --stderr "$WORK/eager.stderr" \
  --lazy-stderr "$WORK/lazy.stderr" \
  --records "$RECORDS"
