#!/usr/bin/env bash
# Run every script in tests/integration/compiler/ against one Perry build:
#   PERRY_BIN=target/release/perry scripts/test/run_compiler_scripts.sh [name...]
# A script joins by being in the folder. Each gets an absolute $PERRY, and exits
# 77 after printing the reason when the host cannot run it.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
PERRY="${PERRY_BIN:-$ROOT/target/release/perry}"
[[ -x "$PERRY" ]] || { echo "no Perry binary at $PERRY; build one or set PERRY_BIN" >&2; exit 2; }
PERRY="$(cd "$(dirname "$PERRY")" && pwd)/$(basename "$PERRY")"
export PERRY PERRY_NO_AUTO_OPTIMIZE=1
export PERRY_RUNTIME_DIR="${PERRY_RUNTIME_DIR:-$(dirname "$PERRY")}"

for tool in ar cargo cc perl; do
  command -v "$tool" >/dev/null || { echo "$tool is required" >&2; exit 2; }
done

if [[ $# -gt 0 ]]; then
  scripts=("${@/#/$ROOT/tests/integration/compiler/}")
  scripts=("${scripts[@]/%/.sh}")
else
  scripts=("$ROOT"/tests/integration/compiler/*.sh)
fi

log="$(mktemp)"
trap 'rm -f "$log"' EXIT
failed=0
for script in "${scripts[@]}"; do
  name="$(basename "$script" .sh)"
  status=0
  perl -e 'alarm 600; exec @ARGV' bash "$script" >"$log" 2>&1 </dev/null || status=$?
  case "$status" in
    0) echo "PASS $name" ;;
    77) echo "SKIP $name: $(tail -n 1 "$log")" ;;
    *)
      echo "FAIL $name (exit $status)"
      sed 's/^/    /' "$log"
      failed=1
      ;;
  esac
done
exit "$failed"
