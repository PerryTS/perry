#!/usr/bin/env bash
# Build the Linux musl release payload from a glibc host.
#
# perry links libLLVM in-process (default since 2026-08-17), so a musl target
# needs a musl-built LLVM. Cargo build scripts must remain glibc-hosted, though:
# rusqlite's session feature runs bindgen, and a native musl Rust host compiles
# that build script crt-static so it cannot dlopen libclang (#9382). The image
# therefore harvests LLVM 22 and its static libraries from Alpine, then mounts
# the runner's GNU-host Rust toolchain into a glibc final stage and
# cross-compiles the release target.
#
# GTK4 is deliberately absent, matching the old-glibc leg: the UI archive is
# added by the host job afterwards.

set -euo pipefail

target="${1:?usage: build_linux_musl.sh <rust-target>}"
target_dir="${CARGO_TARGET_DIR:-target}"

case "$target" in
  x86_64-unknown-linux-musl)
    expected_machine=x86_64
    rustflags="-C force-unwind-tables=yes -Zuse-sync-unwind=yes -C target-feature=+crt-static -L native=/opt/perry-musl/lib"
    export CC_x86_64_unknown_linux_musl=musl-gcc
    # musl-tools has no C++ compiler; the image names one with Alpine's
    # libstdc++ headers (perry-codegen's LLVM adapter).
    export CXX_x86_64_unknown_linux_musl="${PERRY_MUSL_CXX:?musl image names no target C++ compiler}"
    export CXXFLAGS_x86_64_unknown_linux_musl="--target=x86_64-unknown-linux-musl ${PERRY_MUSL_CXXFLAGS:?}"
    export AR_x86_64_unknown_linux_musl=ar
    # cc-rs' default, x86_64-linux-musl-ranlib, does not exist (CMake's static
    # archive step in libz-ng-sys).
    export RANLIB_x86_64_unknown_linux_musl=ranlib
    ;;
  aarch64-unknown-linux-musl)
    expected_machine=aarch64
    rustflags="-C force-unwind-tables=yes -Zuse-sync-unwind=yes -C target-feature=+crt-static -L native=/opt/perry-musl/lib"
    export CC_aarch64_unknown_linux_musl=musl-gcc
    # musl-tools has no C++ compiler; the image names one with Alpine's
    # libstdc++ headers (perry-codegen's LLVM adapter).
    export CXX_aarch64_unknown_linux_musl="${PERRY_MUSL_CXX:?musl image names no target C++ compiler}"
    export CXXFLAGS_aarch64_unknown_linux_musl="--target=aarch64-unknown-linux-musl ${PERRY_MUSL_CXXFLAGS:?}"
    export AR_aarch64_unknown_linux_musl=ar
    # cc-rs' default, aarch64-linux-musl-ranlib, does not exist (CMake's static
    # archive step in libz-ng-sys).
    export RANLIB_aarch64_unknown_linux_musl=ranlib
    ;;
  *)
    echo "unsupported musl release target: $target" >&2
    exit 2
    ;;
esac

machine=$(uname -m)
if [ "$machine" != "$expected_machine" ]; then
  echo "container architecture is $machine; $target needs $expected_machine" >&2
  exit 1
fi

# Bindgen's build script must be dynamically linked so it can load libclang.
# Refuse a native-musl host: that is the exact configuration from #9382.
if ! getconf GNU_LIBC_VERSION 2>/dev/null | grep -q '^glibc '; then
  echo "this script needs a glibc host so bindgen can dlopen libclang" >&2
  exit 1
fi

: "${LLVM_SYS_221_PREFIX:=/usr/lib/llvm22}"
export LLVM_SYS_221_PREFIX
"$LLVM_SYS_221_PREFIX/bin/llvm-config" --version | grep -q '^22\.' || {
  echo "musl image does not provide LLVM 22 under $LLVM_SYS_221_PREFIX" >&2
  exit 1
}

export PATH="${CARGO_HOME:-/opt/cargo}/bin:$PATH"
command -v rustup >/dev/null || {
  echo "rustup not found on PATH ($PATH)" >&2
  exit 1
}

rust_host=$(rustc -vV | sed -n 's/^host: //p')
expected_rust_host="$expected_machine-unknown-linux-gnu"
if [ "$rust_host" != "$expected_rust_host" ]; then
  echo "Rust host is $rust_host; $target needs native host $expected_rust_host" >&2
  exit 1
fi

# GNU ld's LTO plugin cannot consume every bitcode archive in this workspace
# (the failure depends on which C dependency was cached). rust-lld avoids that
# host-plugin coupling while musl-gcc remains cc-rs's C compiler above.
rust_sysroot=$(rustc --print sysroot)
rust_lld="$rust_sysroot/lib/rustlib/$rust_host/bin/rust-lld"
if [ ! -x "$rust_lld" ]; then
  echo "rust-lld not found at $rust_lld" >&2
  exit 1
fi

case "$target" in
  x86_64-unknown-linux-musl)
    export CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER="$rust_lld"
    export CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_RUSTFLAGS="$rustflags"
    ;;
  aarch64-unknown-linux-musl)
    export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER="$rust_lld"
    export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_RUSTFLAGS="$rustflags"
    ;;
esac

test -s /opt/perry-musl/lib/libstdc++.a || {
  echo "musl target libraries are missing from /opt/perry-musl/lib" >&2
  exit 1
}

rustup target add "$target"

if ! command -v mbx >/dev/null 2>&1; then
  echo "Mr Boxington is required; install the pinned version with make mbx-deps" >&2
  exit 1
fi
cargo_build=(mbx build)

wasi_features=()
if [[ "${PERRY_RELEASE_WASI:-0}" == 1 ]]; then
  wasi_features=(--features perry/target-wasi)
  # Without these archives perry still builds, and `--target web` would then
  # need a wasm-ld on the user's machine.
  for lld in liblldWasm.a liblldCommon.a; do
    test -s "${PERRY_LLD_DIR:?musl image names no static lld}/lib/$lld" || {
      echo "static lld is missing: $PERRY_LLD_DIR/lib/$lld" >&2
      exit 1
    }
  done
fi

"${cargo_build[@]}" --profile prod --target "$target" -p perry "${wasi_features[@]}"
"${cargo_build[@]}" --profile prod --target "$target" -p perry-runtime -p perry-runtime-static
"${cargo_build[@]}" --profile prod --target "$target" -p perry-stdlib -p perry-stdlib-static
# The compiler, both shipped wrapper archives and every native extension in one
# graph (#7358), so they share one feature union. #5716: the governance
# inventory is the explicit shipping set. Best-effort per crate, as on the other
# release legs: if the combined build fails the core must still build alone,
# and each extension is then retried on its own.
governed_ext_packages=$(./scripts/release_ext_packages.sh)
core_packages=(-p perry -p perry-runtime-static -p perry-stdlib-static "${wasi_features[@]}")
ext_packages=()
while IFS= read -r package; do
  ext_packages+=(-p "$package")
done <<< "$governed_ext_packages"
if ! "${cargo_build[@]}" --keep-going --profile prod --target "$target" \
  "${core_packages[@]}" "${ext_packages[@]}"; then
  echo "::warning::combined ext build failed on the musl target; building the core alone, then each extension on its own"
  "${cargo_build[@]}" --profile prod --target "$target" "${core_packages[@]}"
  while IFS= read -r package; do
    echo "::group::build $package"
    "${cargo_build[@]}" --profile prod --target "$target" "${core_packages[@]}" -p "$package" \
      || echo "  (skipped $package -- failed to build on the musl target)"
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
# sources, for the host CTEVAL runs on (Linux x86_64).
if [[ "$target" == x86_64-* ]]; then
  PERRY_CTEVAL_CARGO="${cargo_build[*]}" PERRY_CTEVAL_SIDECARS=0 \
    bash scripts/build_cteval_runtime.sh "$target" prod
fi

# GC effects sidecars (<archive>.gc-effects) over the final runtime bytes.
# The analyzer runs on the glibc host, so it links the host's LLVM 22, not the
# musl-built tree the target binaries use.
LLVM_SYS_221_PREFIX="${PERRY_HOST_LLVM_PREFIX:?musl image names no host LLVM}" \
  bash scripts/gc_call_effects/sidecars.sh "$target_dir/$target/prod"

# A dynamically linked binary can run on the glibc build host and still fail
# immediately for users on Alpine. Gate the artifact itself, not just the
# Cargo exit status.
compiler="$target_dir/$target/prod/perry"
# `file` 5.39 (Debian 11) calls static PIE "dynamically linked" merely because
# it has a PT_DYNAMIC relocation table. Log its summary, but use the ELF
# interpreter and dependency tables below as the portable pass/fail criteria.
file "$compiler"
if readelf -l "$compiler" | grep -q ' INTERP '; then
  echo "musl compiler unexpectedly contains a program interpreter" >&2
  exit 1
fi
if readelf -d "$compiler" | grep -q '(NEEDED)'; then
  echo "musl compiler unexpectedly contains dynamic dependencies" >&2
  readelf -d "$compiler" >&2
  exit 1
fi
"$compiler" --version
