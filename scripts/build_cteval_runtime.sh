#!/usr/bin/env bash
# Build the CTEVAL runner's runtime archives.
#
# CTEVAL is on by default (PERRY_CTEVAL=0 turns it off). A CTEVAL compile, on
# a Linux x86_64 glibc host, links its program twice: first the build-time
# runner, which runs the candidate module inits and writes their image, then
# the program itself. The runner links these archives instead of the ordinary
# ones: the same runtime and stdlib built with PERRY_RUNTIME_CTEVAL_RUNNER=1
# (`cfg(perry_cteval_runner)`), where every runtime funnel that enters a
# callee's body checks the callee while a candidate init runs. The program
# links the ordinary archives, which carry no check. Build them wherever the
# ordinary archives are built, from the same sources: a perry that finds no
# runner archive beside its runtime compiles without CTEVAL and says so (an
# explicit PERRY_CTEVAL=1 fails instead). The Linux x86_64 glibc release leg
# builds and ships them (scripts/build_linux_glibc_2_31.sh); a musl host is not
# a CTEVAL host (the runtime's build.rs refuses the variable there).
#
#   scripts/build_cteval_runtime.sh [<target-triple>] [<profile>]
#
# Output, beside the ordinary archives in $CARGO_TARGET_DIR/<profile>:
# libperry_runtime_cteval.a and libperry_stdlib_cteval.a, plus their
# .gc-effects sidecars. With PERRY_RUNTIME_INSTRUMENTS=1 it builds the runner
# variant of the instrumented archives instead (libperry_runtime_instr_cteval.a,
# libperry_stdlib_instr_cteval.a), which an instrumented compile's runner links.
#
# The variant is a second Cargo graph (the env var changes the runtime's cfg),
# so it builds in its own target dir: ${CARGO_TARGET_DIR}-cteval (or
# ${CARGO_TARGET_DIR}-instr-cteval), or PERRY_CTEVAL_TARGET_DIR.
#
# PERRY_CTEVAL_CARGO names the build command (default `cargo build`; the
# release scripts pass `mbx build`). PERRY_CTEVAL_SIDECARS=0 leaves the
# .gc-effects sidecars to the caller (a release script writes them once over
# all its archives).
set -euo pipefail
target="${1:-}"
profile="${2:-release}"
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"
ordinary="${CARGO_TARGET_DIR:-target}"
suffix=_cteval
dir_suffix=-cteval
if [[ "${PERRY_RUNTIME_INSTRUMENTS:-}" == 1 ]]; then
  suffix=_instr_cteval
  dir_suffix=-instr-cteval
fi
variant="${PERRY_CTEVAL_TARGET_DIR:-${ordinary}${dir_suffix}}"
profile_dir="$profile"
[[ "$profile" == "dev" ]] && profile_dir=debug
args=(--profile "$profile")
sub="$profile_dir"
if [[ -n "$target" ]]; then
  args+=(--target "$target")
  sub="$target/$profile_dir"
fi
unset RUSTFLAGS
if [[ -n "${PERRY_CTEVAL_RUSTFLAGS:-}" ]]; then
  export RUSTFLAGS="$PERRY_CTEVAL_RUSTFLAGS"
fi
read -r -a build <<< "${PERRY_CTEVAL_CARGO:-cargo build}"
env CARGO_TARGET_DIR="$variant" PERRY_RUNTIME_CTEVAL_RUNNER=1 \
  "${build[@]}" -p perry-runtime-static -p perry-stdlib-static "${args[@]}"
mkdir -p "$ordinary/$sub"
for name in libperry_runtime libperry_stdlib; do
  [[ -f "$variant/$sub/$name.a" ]] || { echo "build_cteval_runtime.sh: no $variant/$sub/$name.a" >&2; exit 1; }
  cp "$variant/$sub/$name.a" "$ordinary/$sub/$name$suffix.a"
done
if [[ "${PERRY_CTEVAL_SIDECARS:-1}" != 0 ]]; then
  "$root/scripts/gc_call_effects/sidecars.sh" "$ordinary/$sub"
fi
echo "build_cteval_runtime.sh: libperry_runtime$suffix.a and libperry_stdlib$suffix.a in $ordinary/$sub"
