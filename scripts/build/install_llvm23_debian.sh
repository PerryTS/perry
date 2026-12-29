#!/bin/sh
set -eu

# Both Bookworm images need matching LLVM libraries and clang for native links.
curl --proto '=https' --tlsv1.2 -fsSL --retry 3 \
  https://apt.llvm.org/llvm-snapshot.gpg.key -o /usr/share/keyrings/llvm.asc
printf '%s\n' 'deb [signed-by=/usr/share/keyrings/llvm.asc] https://apt.llvm.org/bookworm/ llvm-toolchain-bookworm-23 main' \
  > /etc/apt/sources.list.d/llvm23.list
apt-get update -o Acquire::Retries=3
DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
  llvm-23-dev llvm-23-tools libpolly-23-dev libzstd-dev clang-23
rm -rf /var/lib/apt/lists/*
/usr/lib/llvm-23/bin/llvm-config --version | grep -q '^23\.'
/usr/lib/llvm-23/bin/clang --version | grep -q 'version 23\.'
