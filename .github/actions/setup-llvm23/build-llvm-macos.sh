#!/usr/bin/env bash
# Builds the part of LLVM that Perry links on macOS and installs it in <prefix>.
# Homebrew has no x86_64 macOS bottle, and its formula adds clang, MLIR, Polly
# and every target: more than four hours on an Intel runner. Perry links the
# static libraries of three targets (inkwell's features in perry-codegen and
# the analyzer in perry-gc-effects); the static lld step needs the CMake
# package and llvm-tblgen.
#
# The hash of this file names the archive an Intel runner keeps, so any edit
# here makes the next release run on main compile LLVM once.
set -euo pipefail
prefix="${1:?usage: build-llvm-macos.sh <prefix>}"
version=23.1.8
sha256=3c29e3e3f31b01df916fabbbf3590bb1901e6e88f96daa1891f9722a33916433

work="$(mktemp -d "${RUNNER_TEMP:-/tmp}/llvm23-build.XXXXXX")"
trap 'rm -rf "$work"' EXIT
curl -fsSL --retry 5 --retry-all-errors --connect-timeout 30 --max-time 900 -o "$work/src.tar.xz" \
  "https://github.com/llvm/llvm-project/releases/download/llvmorg-$version/llvm-project-$version.src.tar.xz"
echo "$sha256  $work/src.tar.xz" | shasum -a 256 -c -
mkdir "$work/src"
tar -xf "$work/src.tar.xz" -C "$work/src" --strip-components 1
rm "$work/src.tar.xz"

if command -v ninja; then export CMAKE_GENERATOR=Ninja; fi
# 13.0 is the deployment target of the release. Without zstd, Z3 and libxml2,
# `llvm-config --system-libs` names only libraries every Mac has.
cmake -S "$work/src/llvm" -B "$work/build" \
  -DCMAKE_BUILD_TYPE=Release \
  -DCMAKE_INSTALL_PREFIX="$prefix" \
  -DCMAKE_OSX_DEPLOYMENT_TARGET=13.0 \
  -DLLVM_TARGETS_TO_BUILD="X86;AArch64;WebAssembly" \
  -DLLVM_ENABLE_RTTI=ON \
  -DLLVM_ENABLE_ZSTD=OFF \
  -DLLVM_ENABLE_Z3_SOLVER=OFF \
  -DLLVM_ENABLE_LIBXML2=OFF \
  -DLLVM_ENABLE_LIBEDIT=OFF \
  -DLLVM_INCLUDE_BENCHMARKS=OFF \
  -DLLVM_INCLUDE_DOCS=OFF \
  -DLLVM_INCLUDE_EXAMPLES=OFF \
  -DLLVM_INCLUDE_TESTS=OFF \
  -DLLVM_DISTRIBUTION_COMPONENTS="llvm-config;llvm-headers;llvm-libraries;cmake-exports;llvm-tblgen"
cmake --build "$work/build" --target install-distribution -j "$(sysctl -n hw.ncpu)"
