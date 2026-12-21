#!/usr/bin/env bash
# macOS, in a logged-in session (a window opens briefly). Builds main.ts with PERRY (default:
# target/release/perry) and checks the sizes its resize callbacks got.
set -euo pipefail
[ "$(uname)" = Darwin ] || { echo "SKIP resize_macos: macOS only"; exit 0; }
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../../../.." && pwd)"
PERRY="${PERRY:-$ROOT/target/release/perry}"
OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT
(cd "$HERE" && "$PERRY" compile main.ts -o "$OUT/resize" >/dev/null)
BIN="$OUT/resize"
[ -d "$OUT/resize.app" ] && BIN="$OUT/resize.app/Contents/MacOS/resize"
"$BIN" > "$OUT/log" 2>&1
cat "$OUT/log"
expect() { grep -qx "$1" "$OUT/log" || { echo "FAIL resize_macos: no line '$1'"; exit 1; }; }
expect "box 120"
expect "box 200"
expect "body 400 300"
[ "$(grep -c '^box 120$' "$OUT/log")" = 1 ] || { echo "FAIL resize_macos: a size was reported twice"; exit 1; }
echo "PASS resize_macos"
