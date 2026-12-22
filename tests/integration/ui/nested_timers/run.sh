#!/usr/bin/env bash
# Run in a desktop session or under xvfb-run on Linux.
set -euo pipefail
unset PERRY_UI_TEST_MODE
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../../../.." && pwd)"
out="$(mktemp -d)"
trap 'rm -rf "$out"' EXIT
node "$root/tests/parity/node-suite/timers/nested-turn.ts" > "$out/expected"
(cd "$here" && "${PERRY:-$root/target/release/perry}" compile main.ts -o "$out/timers")
bin="$out/timers"
if [[ -d "$bin.app" ]]; then bin="$bin.app/Contents/MacOS/timers"; fi
python3 - "$bin" > "$out/actual" <<'PY'
import subprocess, sys
subprocess.run([sys.argv[1]], timeout=10, check=True)
PY
diff -u "$out/expected" "$out/actual"
