#!/usr/bin/env bash
# Build the Linux GNU release payload inside a glibc 2.31 container.
#
# GTK4 is deliberately absent here. Its WebKitGTK/libshumate dependencies need
# the Ubuntu 24.04 host used by release-packages.yml; that job adds the UI
# archive after this script has produced the compiler and non-UI archives.

set -euo pipefail

target="${1:?usage: linux_glibc_2_31.sh <rust-target>}"
target_dir="${CARGO_TARGET_DIR:-target}"

case "$target" in
  x86_64-unknown-linux-gnu)
    expected_machine=x86_64
    ;;
  aarch64-unknown-linux-gnu)
    expected_machine=aarch64
    ;;
  *)
    echo "unsupported old-glibc release target: $target" >&2
    exit 2
    ;;
esac

machine=$(uname -m)
if [ "$machine" != "$expected_machine" ]; then
  echo "container architecture is $machine; $target needs $expected_machine" >&2
  exit 1
fi

glibc_version=$(getconf GNU_LIBC_VERSION | awk '{print $2}')
if [ "$glibc_version" != "2.31" ]; then
  echo "expected the glibc 2.31 sysroot, found glibc $glibc_version" >&2
  exit 1
fi

: "${LLVM_SYS_231_PREFIX:=/usr/lib/llvm-23}"
export LLVM_SYS_231_PREFIX
"$LLVM_SYS_231_PREFIX/bin/llvm-config" --version | grep -q '^23\.' || {
  echo "old-sysroot image does not provide LLVM 23 under $LLVM_SYS_231_PREFIX" >&2
  exit 1
}

# The image deliberately ships no Rust toolchain: release-packages.yml mounts
# the runner's ~/.cargo and ~/.rustup and points CARGO_HOME/RUSTUP_HOME at
# them. Those give cargo its data, not its binaries — nothing puts
# $CARGO_HOME/bin on PATH inside the container, so `rustup` and `cargo`
# resolved to nothing and the leg died with exit 127. This leg was added in
# #8350 (2026-08-18), after the last successful release, so it had never once
# run to completion.
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
command -v rustup >/dev/null || {
  echo "rustup not found on PATH ($PATH) — is \$CARGO_HOME/bin mounted?" >&2
  exit 1
}

rustup target add "$target"

if ! command -v mbx >/dev/null 2>&1; then
  echo "Mr Boxington is required; install the pinned version with make mbx-deps" >&2
  exit 1
fi
source scripts/release/release_rustflags.sh
release_flags "$target"
cargo_build=(mbx build)
wasi_features=()
if [[ "${PERRY_RELEASE_WASI:-0}" == 1 ]]; then
  wasi_features=(--features perry/target-wasi)
  # Without these archives perry still builds, and `--target web` would then
  # need a wasm-ld on the user's machine.
  for lld in liblldWasm.a liblldCommon.a; do
    test -s "$LLVM_SYS_231_PREFIX/lib/$lld" || {
      echo "static lld is missing: $LLVM_SYS_231_PREFIX/lib/$lld" >&2
      exit 1
    }
  done
fi

"${cargo_build[@]}" --profile prod --target "$target" -p perry "${wasi_features[@]}"
"${cargo_build[@]}" --profile prod --target "$target" -p perry-runtime -p perry-runtime-static
"${cargo_build[@]}" --profile prod --target "$target" -p perry-stdlib -p perry-stdlib-static

# Match the ordinary release leg's best-effort extension-library build. #5716:
# enumerate the explicit governance inventory rather than every matching
# directory. Build perry, both wrappers and every extension in ONE invocation
# so Cargo resolves one feature union and the final linker can deduplicate
# shared dependencies (#7358). One invocation per extension gave each its own
# union and recompiled perry, the runtime and stdlib for every extension. If
# the combined build fails, the core must still build alone, and each
# extension is then retried on its own.
governed_ext_packages=$(./scripts/release/release_ext_packages.sh)
core_packages=(-p perry -p perry-runtime-static -p perry-stdlib-static "${wasi_features[@]}")
ext_packages=()
while IFS= read -r package; do
  ext_packages+=(-p "$package")
done <<< "$governed_ext_packages"
if ! "${cargo_build[@]}" --keep-going --profile prod --target "$target" \
  "${core_packages[@]}" "${ext_packages[@]}"; then
  echo "::warning::combined ext build failed on the glibc 2.31 sysroot; building the core alone, then each extension on its own"
  "${cargo_build[@]}" --profile prod --target "$target" "${core_packages[@]}"
  while IFS= read -r package; do
    echo "::group::build $package"
    "${cargo_build[@]}" --profile prod --target "$target" "${core_packages[@]}" -p "$package" \
      || echo "  (skipped $package -- failed to build on the glibc 2.31 sysroot)"
    echo "::endgroup::"
  done <<< "$governed_ext_packages"
fi

# The WebAssembly host archive: perry links it for a WebAssembly program and
# never builds it while compiling. lto=false, as in release-packages.yml: an
# ["rlib", "staticlib"] crate is never LTO'd, and under lto="thin" cargo would
# embed LLVM bitcode in every object it ships.
CARGO_PROFILE_PROD_LTO=false \
  "${cargo_build[@]}" --profile prod --target "$target" -p perry-wasm-host

# CTEVAL's runner archives (libperry_{runtime,stdlib}_cteval.a), from the same
# sources, for the host CTEVAL runs on (Linux x86_64); the smoke compile below
# runs CTEVAL with them.
if [[ "$target" == x86_64-* ]]; then
  PERRY_CTEVAL_RUSTFLAGS="$RUSTFLAGS" PERRY_CTEVAL_CARGO="${cargo_build[*]}" PERRY_CTEVAL_SIDECARS=0 \
    bash scripts/build/cteval_runtime.sh "$target" prod
fi

# GC effects sidecars (<archive>.gc-effects) over the final runtime bytes: the
# ext loop above re-links the runtime, so this is the last write. The table
# depends only on the bytes, so building it in the container changes nothing.
bash scripts/gc_call_effects/sidecars.sh "$target_dir/$target/prod"

compiler="$target_dir/$target/prod/perry"
max_glibc=$(
  readelf --version-info "$compiler" \
    | grep -oE 'GLIBC_[0-9]+(\.[0-9]+)+' \
    | sed 's/^GLIBC_//' \
    | sort -Vu \
    | tail -1
)
if [ -z "$max_glibc" ] || [ "$(printf '%s\n' "$max_glibc" "2.31" | sort -V | tail -1)" != "2.31" ]; then
  echo "compiler requires GLIBC_${max_glibc:-unknown}; expected no newer than GLIBC_2.31" >&2
  exit 1
fi

# Exercise both the compiler (which statically links LLVM 23) and the shipped
# runtime/stdlib archives before the noble-built GTK4 archive is added.
smoke_dir=$(mktemp -d)
trap 'rm -rf "$smoke_dir"' EXIT
cat > "$smoke_dir/hello.ts" <<'TS'
const values = [1, 2, 3].map((value) => value * 2);
console.log(`old-glibc ${values.join(",")}`);
TS
"$compiler" --version
"$compiler" "$smoke_dir/hello.ts" -o "$smoke_dir/hello"
test "$("$smoke_dir/hello")" = "old-glibc 2,4,6"

echo "Linux GNU release payload built and exercised on glibc $glibc_version (max symbol GLIBC_$max_glibc)"
