#!/usr/bin/env bash
# libperry_stdlib.a bundles perry-runtime, and a program that links it takes
# the runtime from there. A function that copy lacks comes from
# libperry_runtime.a with the objects it needs: a second runtime that nothing
# initialises, which aborts on first use ("Perry ShapeId space exhausted" at
# the first regex literal). The copy lacks one when cargo built it with fewer
# perry-runtime features, which a separate invocation for the stdlib does.
#
#   scripts/check_stdlib_runtime_build.sh target/aarch64-apple-ios/prod
set -euo pipefail
dir="${1:?usage: check_stdlib_runtime_build.sh <lib-dir>}"
nm=$(command -v llvm-nm || command -v nm)
exports() {
  "$nm" -g --defined-only "$dir/$1" 2>/dev/null \
    | awk 'NF == 3 { print $3 }' | grep -E '^_?(js|perry)_' | sort -u
}
runtime=$(exports libperry_runtime.a)
missing=$(comm -23 <(echo "$runtime") <(exports libperry_stdlib.a))
if [ -n "$missing" ]; then
  echo "::error::$dir/libperry_stdlib.a bundles a perry-runtime without $(wc -l <<<"$missing" | tr -d ' ') functions of libperry_runtime.a; build both in one cargo invocation:"
  echo "$missing"
  exit 1
fi
echo "ok: $dir/libperry_stdlib.a defines every runtime function of libperry_runtime.a"
