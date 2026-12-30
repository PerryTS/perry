#!/usr/bin/env bash
# Move Perry to a new version: scripts/release/set_version.sh <version>
#
# Changes [workspace.package].version in Cargo.toml, the only copy, and our own crates in
# the lock files. Offline. scripts/check/workspace_architecture.py checks the result.
set -euo pipefail
cd "$(dirname "$0")/../.."

new="${1:-}"
old="$(sed -n '/^\[workspace\.package\]/,/^\[/p' Cargo.toml | sed -n 's/^version = "\(.*\)"$/\1/p')"
if ! [[ $# -eq 1 && "$new" =~ ^(0|[1-9][0-9]*)(\.(0|[1-9][0-9]*)){2}$ ]]; then
  echo "usage: $0 <major.minor.patch>   (now $old)" >&2
  exit 2
fi
if [[ "$new" == "$old" || "$(printf '%s\n' "$old" "$new" | sort -V | tail -n 1)" != "$new" ]]; then
  echo "error: $new is not greater than $old, the version in Cargo.toml" >&2
  exit 1
fi

before="$(mktemp)"
cp Cargo.toml "$before"
trap 'cat "$before" > Cargo.toml; echo "error: Cargo.toml has $old again; run this command again" >&2' ERR
sed "/^\[workspace\.package\]/,/^\[/s/^version = \".*\"/version = \"$new\"/" "$before" > Cargo.toml
changed=(Cargo.toml)
while IFS= read -r lock; do
  cargo update --quiet --offline --workspace --manifest-path "${lock%.lock}.toml"
  changed+=("$lock")
done < <(git grep -l '^name = "perry-abi"$' -- '*Cargo.lock')
rm "$before"

echo "$old -> $new in:"
printf '  %s\n' "${changed[@]}"
