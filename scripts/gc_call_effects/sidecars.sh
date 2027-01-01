#!/usr/bin/env bash
# Write `<archive>.gc-effects` beside every prebuilt runtime archive in a
# directory (design: GC_EFFECTS_AT_BUILD_DESIGN, 4.3). Run it after the last
# cargo call that writes the archives, over the exact bytes that get staged:
#
#   scripts/gc_call_effects/sidecars.sh target/release
#   scripts/gc_call_effects/sidecars.sh target/x86_64-pc-windows-msvc/release
#
# Every recipe that builds libperry_runtime*.a / perry_runtime*.lib calls this
# one script; it is the only way a sidecar is made. The analyzer runs on the
# host, whatever target the archives are for. GC_EFFECTS_BIN=<path> uses a
# prebuilt perry-gc-effects instead of building it.
#
#   scripts/gc_call_effects/sidecars.sh --cargo-profile debug
#
# names the profile directory of the cargo target dir (`$CARGO_TARGET_DIR`,
# default `<workspace>/target`) instead; the test harnesses that build their
# own archives use it.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
if [[ "${1:-}" == "--cargo-profile" ]]; then
  profile="${2:?usage: sidecars.sh --cargo-profile <profile>}"
  target_dir="${CARGO_TARGET_DIR:-$ROOT/target}"
  # `C:\target`, or `\\?\C:\target` of a canonical path.
  [[ "$target_dir" != [A-Za-z]:* && "$target_dir" != \\\\* ]] || target_dir="$(cygpath -u "$target_dir")"
  [[ "$target_dir" = /* ]] || target_dir="$ROOT/$target_dir"
  dir="$target_dir/$profile"
else
  dir="${1:?usage: sidecars.sh <lib-dir> | --cargo-profile <profile>}"
fi
dir="$(cd "$dir" && pwd)"
cd "$ROOT"
case "$(uname -s)" in
  MINGW* | MSYS* | CYGWIN*)
    # The analyzer imports LLVM-C.dll (llvm-sys without static linking).
    if [[ -n "${LLVM_SYS_231_PREFIX:-}" ]]; then
      export PATH="$(cygpath -u "$LLVM_SYS_231_PREFIX")/bin:$PATH"
    fi ;;
esac
gc_effects() {
  if [[ -n "${GC_EFFECTS_BIN:-}" ]]; then
    "$GC_EFFECTS_BIN" "$@"
  else
    cargo run --quiet --release -p perry-gc-effects -- "$@"
  fi
}
sidecars=""
if [[ -n "${GC_EFFECTS_PARALLEL:-}" ]]; then
  # Not for release, prod or dist: there this step rewrites the archive that
  # the next one reads.
  gc_effects sidecars "$dir" &
  sidecars=$!
else
  gc_effects sidecars "$dir"
fi
# R-HELD (ii): every realm body that can run a dispatch helper declares the
# call (`perry-gc-effects held`), checked on the runtime archive just built
# against the realm manifest of the same build. A missing declaration fails
# the build of the archive.
archive=""
for a in "$dir/libperry_runtime.a" "$dir/perry_runtime.lib"; do
  [[ -f "$a" ]] && archive="$a"
done
if [[ -n "$archive" ]]; then
  manifest="$(ls -t "$dir"/build/perry-runtime/*/out/realm-v1.json "$dir"/build/perry-runtime-*/out/realm-v1.json 2>/dev/null | head -1 || true)"
  if [[ -z "$manifest" ]]; then
    echo "sidecars.sh: no realm-v1.json of perry-runtime under $dir/build (held check)" >&2
    exit 1
  fi
  gc_effects held --manifest "$manifest" --archive "$archive" | grep -E "^(held-|FAIL|    path)" >&2
fi
[[ -z "$sidecars" ]] || wait "$sidecars"
