#!/usr/bin/env bash
# macOS, in a logged-in session (a window opens briefly). Builds main.ts with PERRY (default:
# target/release/perry), posts events to it with post.c, and checks what its callbacks got.
set -euo pipefail
[ "$(uname)" = Darwin ] || { echo "SKIP pointer_macos: macOS only"; exit 0; }
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../../../.." && pwd)"
PERRY="${PERRY:-$ROOT/target/release/perry}"
OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT
clang -O1 -framework ApplicationServices "$HERE/post.c" -o "$OUT/post"
(cd "$HERE" && "$PERRY" compile main.ts -o "$OUT/pointer" >/dev/null)
BIN="$OUT/pointer"
[ -d "$OUT/pointer.app" ] && BIN="$OUT/pointer.app/Contents/MacOS/pointer"
"$BIN" > "$OUT/log" 2>&1 &
PID=$!
for _ in $(seq 50); do grep -q '^ready' "$OUT/log" && break; sleep 0.1; done
sleep 1
"$OUT/post" "$PID"
wait "$PID"
cat "$OUT/log"
expect() { grep -qx "$1" "$OUT/log" || { echo "FAIL pointer_macos: no line '$1'"; exit 1; }; }
expect "wheel 0 30 inside"
expect "wheel 0 -80 inside"
expect "delta 5 -3"
expect "down 0"
expect "move outside"
expect "up outside"
echo "PASS pointer_macos"
