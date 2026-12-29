#!/usr/bin/env bash
# Print the explicitly governed perry-ext-* packages a release builds archives
# of: the ones that emit a staticlib. The others are in the stdlib archive.

set -euo pipefail

repo_root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
registry="$repo_root/workspace-architecture.json"

packages=$(
  sed -n \
    's/^[[:space:]]*"\(perry-ext-[A-Za-z0-9-]*\)"[[:space:]]*:[[:space:]]*{[[:space:]]*$/\1/p' \
    "$registry" | sort |
    while IFS= read -r name; do
      if grep -q '^crate-type = .*"staticlib"' "$repo_root/crates/$name/Cargo.toml"; then
        printf '%s\n' "$name"
      fi
    done
)
if [ -z "$packages" ]; then
  echo "no release extension packages found in $registry" >&2
  exit 1
fi

printf '%s\n' "$packages"
