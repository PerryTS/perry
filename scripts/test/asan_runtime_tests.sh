#!/usr/bin/env bash
# Runs perry-runtime's unit tests under AddressSanitizer. Local only: no CI job
# calls it. Arguments go to the test harness, so a module name filters:
#
#   scripts/test/asan_runtime_tests.sh            # the whole suite
#   scripts/test/asan_runtime_tests.sh string::   # one module
#
# It checks blocks of the system allocator: Rust allocations and `gc_malloc`
# objects. The GC arena is mapped memory it knows nothing about, so a stale
# arena pointer goes unseen; use the PERRY_GC_* knobs in
# docs/src/internals/gc-rooting-checks.md for those.
set -euo pipefail
cd "$(dirname "$0")/../.."

skip=(
  # Reads through a stale cursor on purpose.
  --skip sabotage_stale_cursor_after_a_block_change_moves_copies
  # A payload's drop asks its freed cell for the owner.
  --skip t6_t11_finalization_callbacks_stay_out_of_js
  # Assume mimalloc, its page release or allocations within 2 GB of each other.
  --skip mimalloc_heap_mappings_carry_the_perry_vm_tag
  --skip retired_pages_leave_the_footprint
  --skip rejects_a_records_length_that_does_not_end_the_stream
  --skip zero_padding_between_entries_is_skipped
)

host="$(rustc --print host-tuple)"
# The target table is the one Cargo merges with the `[target.*]` flags of
# .cargo/config.toml; those make it ignore `build.rustflags`, and either variable
# replaces every table. The sanitizer would then be off without a word.
unset RUSTFLAGS CARGO_ENCODED_RUSTFLAGS
# First the flags `build.rustflags` carries there. No redzones around globals:
# the runtime walks its linker sections as arrays.
flags="target.$host.rustflags=[
  '-Cforce-unwind-tables=yes', '-Zuse-sync-unwind=yes',
  '-Zsanitizer=address', '-Cllvm-args=-asan-globals=0']"

CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-target/asan}" exec cargo --config "$flags" test \
  --locked --profile perry-dev --target "$host" \
  -p perry-runtime --lib -- "${skip[@]}" "$@"
