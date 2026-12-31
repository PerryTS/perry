#!/usr/bin/env bash
# Check that every native that can make a byte cell (typed array, Buffer,
# ArrayBuffer) says so (crates/perry-gc-effects/src/births.rs), on the
# prebuilt runtime and stdlib archives of a directory:
#
#   scripts/gc_call_effects/births.sh target/release
#
# Rules: scripts/gc_call_effects/byte_cell_births.txt. The run also proves
# that the check can fail: it repeats the walk with one typed-array native
# undeclared, with one cut removed, with a birth placed in a job of the
# runtime that no native calls, and with one more reader of each of three
# hook slots that lead to a cut, and each must turn the check red.
# GC_EFFECTS_BIN=<path> uses a prebuilt perry-gc-effects.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
dir="$(cd "${1:?usage: births.sh <lib-dir>}" && pwd)"
cd "$ROOT"
manifest="$(ls -t "$dir"/build/perry-runtime/*/out/realm-v1.json "$dir"/build/perry-runtime-*/out/realm-v1.json 2>/dev/null | head -1 || true)"
if [[ -z "$manifest" ]]; then
  echo "births.sh: no realm-v1.json of perry-runtime under $dir/build" >&2
  exit 1
fi
args=(births --strict --manifest "$manifest"
  --archive "$dir/libperry_runtime.a" --archive "$dir/libperry_stdlib.a"
  --must-fail-undeclared '%TypedArray%.from'
  --must-fail-without-cut perry_runtime::typedarray_hook_slots::dispatch_typed_array_method
  --must-fail-with-birth perry_runtime::promise::assimilate::promise_resolve_thenable_job
  --must-fail-with-slot-reader perry_runtime::promise::assimilate::promise_resolve_thenable_job=perry_runtime::typedarray_hook_slots::BUFFER_DISPATCH
  --must-fail-with-slot-reader perry_runtime::promise::assimilate::promise_resolve_thenable_job=perry_runtime::typedarray_hook_slots::BUFFER_WRITTEN_DISPATCH
  --must-fail-with-slot-reader perry_runtime::promise::assimilate::promise_resolve_thenable_job=perry_runtime::typedarray_hook_slots::TYPED_ARRAY_METHOD_DISPATCH)
if [[ -n "${GC_EFFECTS_BIN:-}" ]]; then
  "$GC_EFFECTS_BIN" "${args[@]}"
else
  cargo run --quiet --release -p perry-gc-effects -- "${args[@]}"
fi
