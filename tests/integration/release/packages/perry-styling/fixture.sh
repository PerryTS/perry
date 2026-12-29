#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
source ../_fixture_lib.sh
package_dir="$(cd ../../../../../packages/perry-styling && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
cp -R "$package_dir/src" "$package_dir/examples" expected.txt "$work/"
cd "$work"
fixture_setup perry-styling
fixture_compile_run_diff perry-styling src/tokens.test.ts expected.txt

# The committed theme is what the generator writes from the committed tokens.
"$PERRY_BIN" src/cli.ts -o ./cli > cli-compile.log 2>&1
./cli generate --tokens examples/tokens.json --out theme.ts
diff -u examples/theme.ts theme.ts
echo "PASS perry-styling-theme"
