#!/usr/bin/env bash
# libperry_stdlib.a bundles perry-runtime, and a program that links it takes
# the runtime from there. A function that copy lacks comes from
# libperry_runtime.a with the objects it needs: a second runtime that nothing
# initialises, which aborts on first use ("Perry ShapeId space exhausted" at
# the first regex literal). The copy lacks one when cargo built it with fewer
# perry-runtime features, which a separate invocation for the stdlib does.
#
# An Android program that links the stdlib gets no libperry_runtime.a, so such a
# function stays undefined. The Android UI archive bundles the runtime as well;
# name it to check it.
#
#   scripts/release/check_stdlib_runtime_build.sh target/aarch64-apple-ios/prod [archive]
set -euo pipefail
dir="${1:?usage: check_stdlib_runtime_build.sh <lib-dir> [archive]}"
lib="${2:-libperry_stdlib.a}"
# The nm of Xcode cannot read the objects of the LLVM that rustc uses.
nm="${LLVM_SYS_231_PREFIX:-}/bin/llvm-nm"
[ -x "$nm" ] || nm=$(command -v llvm-nm || command -v nm)
exports() {
  # nm fails for a member without symbols, after it has listed the others.
  { "$nm" -g --defined-only "$dir/$1" 2>/dev/null || true; } \
    | tr -d '\r' | awk 'NF == 3 { print $3 }' | { grep -E '^_?(js|perry)_' || true; } | sort -u
}
runtime=$(exports libperry_runtime.a)
bundled=$(exports "$lib")
for archive in "libperry_runtime.a:$runtime" "$lib:$bundled"; do
  if [ -z "${archive#*:}" ]; then
    echo "::error::$nm lists no runtime function of $dir/${archive%%:*}: the archive is missing, empty or unreadable"
    exit 1
  fi
done
missing=$(comm -23 <(echo "$runtime") <(echo "$bundled"))
if [ -n "$missing" ]; then
  echo "::error::$dir/$lib bundles a perry-runtime without $(wc -l <<<"$missing" | tr -d ' ') functions of libperry_runtime.a; build both in one cargo invocation:"
  echo "$missing"
  exit 1
fi
echo "ok: $dir/$lib defines every runtime function of libperry_runtime.a"
