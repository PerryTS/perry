#!/usr/bin/env bash
# Builds main.ts with PERRY (default: target/release/perry) and checks that onEnded arrives
# without a later perry/audio call and that getPosition keeps pace with the clock. Needs an
# audio output device (it plays at volume 0).
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../../../.." && pwd)"
PERRY="${PERRY:-$ROOT/target/release/perry}"
OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT
(cd "$HERE" && "$PERRY" compile main.ts -o "$OUT/ended" >/dev/null)
"$OUT/ended" > "$OUT/log" 2>&1 &
PID=$!
for _ in $(seq 50); do kill -0 "$PID" 2>/dev/null || break; sleep 0.1; done
if kill -0 "$PID" 2>/dev/null; then
  kill "$PID"
  echo "FAIL ended_position: still running after 5 s"
  cat "$OUT/log"
  exit 1
fi
cat "$OUT/log"
expect() { grep -qx "$1" "$OUT/log" || { echo "FAIL ended_position: no line '$1'"; exit 1; }; }
expect "pace ok"
expect "ended on time"
echo "PASS ended_position"
