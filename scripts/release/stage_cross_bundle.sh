#!/usr/bin/env bash
# Package the archives built for one target as perry-cross-<triple>.tar.gz,
# with its manifest.json and a .sha256 beside it. Run it after the GC effects
# sidecars: the manifest holds the hash of the exact bytes.
#
#   SOURCE_REVISION=<commit> scripts/release/stage_cross_bundle.sh <triple> <ui-lib>
#
# A missing archive fails: a bundle never ships without one of its libraries.
# The manifest schema is the WASI bundle's; scripts/release/stage_npm.sh turns
# it into the target.json that perry matches against its own build.
set -euo pipefail
target="${1:?usage: stage_cross_bundle.sh <triple> <ui-lib>}"
ui_lib="${2:?usage: stage_cross_bundle.sh <triple> <ui-lib>}"
: "${SOURCE_REVISION:?the commit the archives were built from}"
version=$(grep -m1 '^version' Cargo.toml | sed -E 's/.*"([^"]+)".*/\1/')
archive="perry-cross-$target.tar.gz"
staging=$(mktemp -d)
# mktemp makes it 0700, and GNU tar gives that mode to the directory a bundle is extracted into.
chmod 755 "$staging"
trap 'rm -rf "$staging"' EXIT

# macOS ships `shasum`, Linux `sha256sum`.
sha256() { if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1"; else shasum -a 256 "$1"; fi; }

files='[]'
for lib in libperry_runtime.a libperry_stdlib.a libperry_runtime.a.gc-effects "$ui_lib"; do
  src="target/$target/prod/$lib"
  if [ ! -s "$src" ]; then
    echo "::error::$src is missing or empty after the build; $archive is not packaged"
    exit 1
  fi
  cp "$src" "$staging/$lib"
  sha=$(sha256 "$staging/$lib" | cut -d' ' -f1)
  size=$(wc -c < "$staging/$lib" | tr -d ' ')
  files=$(jq -n --argjson acc "$files" --arg path "$lib" --arg sha "$sha" --argjson size "$size" \
    '$acc + [{path: $path, sha256: $sha, size: $size}]')
done
jq -n --arg v "$version" --arg t "$target" --arg r "$SOURCE_REVISION" --argjson files "$files" \
  '{schema_version: 1, perry_version: $v, source_revision: $r, target_triple: $t, files: $files}' \
  > "$staging/manifest.json"
cat "$staging/manifest.json"
# Without it the tar of macOS adds a ._ file for each file that has extended attributes.
COPYFILE_DISABLE=1 tar czf "$archive" -C "$staging" .
sha256 "$archive" > "$archive.sha256"
cat "$archive.sha256"
