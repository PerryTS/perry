#!/usr/bin/env bash
# Builds main.ts with PERRY (default: target/release/perry) and checks loadSoundPcm and
# setLowpass. Needs an audio output device (it plays at volume 0).
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../../../.." && pwd)"
PERRY="${PERRY:-$ROOT/target/release/perry}"
OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT
(cd "$HERE" && "$PERRY" compile main.ts -o "$OUT/pcm" >/dev/null)
"$OUT/pcm" > "$OUT/log" 2>&1 || true
cat "$OUT/log"
expect() { grep -qx "$1" "$OUT/log" || { echo "FAIL pcm_lowpass: no line '$1'"; exit 1; }; }
expect "sound true"
expect "duration 0.250"
expect "bad channels 0"
expect "bad rate 0"
expect "bad frames 0"
expect "empty 0"
expect "array TypeError"
expect "voice true"
expect "playing yes"
expect "lowpass set"
expect "moving yes"
expect "again true"
expect "done"
echo "PASS pcm_lowpass"
