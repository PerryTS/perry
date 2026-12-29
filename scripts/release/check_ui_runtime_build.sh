#!/usr/bin/env bash
# The Windows UI archive bundles perry-runtime, and a perry/ui program links it
# beside the stdlib archive, which bundles perry-runtime too. perry drops the
# UI copy only when both came from one compilation of the crate (`strip_dedup`),
# which cargo gives them only in one invocation. Two builds do not link: each
# has its own default for every weak external of the runtime (LNK1227).
#
#   scripts/release/check_ui_runtime_build.sh target/x86_64-pc-windows-msvc/prod
set -euo pipefail
dir="${1:?usage: check_ui_runtime_build.sh <lib-dir>}"
builds() {
  llvm-ar t "$dir/$1" | tr -d '\r' \
    | sed -n 's/.*\(perry_runtime-[0-9a-f]\{16\}\.perry_runtime\.[0-9a-f]*\).*/\1/p' | sort -u
}
ui=$(builds perry_ui_windows.lib)
stdlib=$(builds perry_stdlib.lib)
if [ -z "$ui" ] || [ "$ui" != "$stdlib" ]; then
  echo "::error::perry_ui_windows.lib bundles perry-runtime build '$ui', perry_stdlib.lib bundles '$stdlib'; build both in one cargo invocation (#14960)"
  exit 1
fi
echo "one perry-runtime build: $ui"
