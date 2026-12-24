#!/usr/bin/env bash
# `require` of a path computed from process.cwd() loads a precompiled module
# graph once, cold and warm, under twenty concurrent requests.
set -euo pipefail

FIXTURE="$(cd "$(dirname "$0")" && pwd)/path-modules"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

cd "$FIXTURE"
"$PERRY" compile --no-cache entry.js -o "$WORK/path-modules"
# A lost waiter parks the program forever.
OUTPUT="$(perl -e 'alarm 30; exec @ARGV' "$WORK/path-modules" 2>&1)" || {
  echo "timed out or exited non-zero: $OUTPUT"
  exit 1
}
[[ "$OUTPUT" == "cold and warm path modules ok" ]] || { echo "unexpected output: $OUTPUT"; exit 1; }
