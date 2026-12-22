#!/usr/bin/env bash
# Tier-3 fixture: hono-basic.
#
# Verifies that a real `import { Hono } from "hono"` package — compiled
# natively via `perry.compilePackages` — exercises route registration,
# JSON response, path params, and the notFound fallback, byte-for-byte
# matching Node's `--experimental-strip-types` output.
#
# Acceptance:
#   - `npm ci` installs hono into ./node_modules
#   - `perry entry.ts -o ./out` exits 0
#   - `./out` produces stdout matching expected.txt byte-for-byte
#   - `node --experimental-strip-types entry.ts` ALSO produces that same
#     output (sanity check that expected.txt is still in sync with the
#     pinned hono version + node version)

set -uo pipefail
cd "$(dirname "$0")"
. "../_fixture_lib.sh"

NAME="hono-basic"

fixture_setup "$NAME" || exit 1

# 1. Compile with Perry.
echo "  [1/3] perry compile entry.ts..."
if ! "$PERRY_BIN" entry.ts -o ./out > perry-compile.log 2>&1; then
    echo "FAIL $NAME — perry compile errored"
    sed 's/^/    /' perry-compile.log | tail -40
    exit 1
fi

# 2. Run the compiled binary and capture stdout.
echo "  [2/3] ./out..."
if ! ./out > perry-out.txt 2> perry-run.log; then
    echo "FAIL $NAME — perry binary exited non-zero"
    sed 's/^/    /' perry-run.log | tail -40
    echo "    --- stdout (truncated) ---"
    sed 's/^/    /' perry-out.txt | tail -20
    exit 1
fi

# 3. Diff against expected.txt. Optionally re-run Node to verify
# expected.txt is still accurate against the pinned hono version.
echo "  [3/3] diff against expected.txt..."
if ! diff -u expected.txt perry-out.txt > diff.log; then
    echo "FAIL $NAME — perry output diverges from expected.txt"
    sed 's/^/    /' diff.log
    if command -v node >/dev/null 2>&1; then
        node --experimental-strip-types entry.ts > node-out.txt 2>/dev/null || true
        if [[ -s node-out.txt ]] && ! diff -q expected.txt node-out.txt > /dev/null 2>&1; then
            echo "    NOTE: expected.txt is also out of sync with node — refresh it"
            diff -u expected.txt node-out.txt | head -20 | sed 's/^/      /'
        fi
    fi
    exit 1
fi

echo "PASS $NAME"
