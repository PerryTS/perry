#!/usr/bin/env bash
#
# Emit the LLVM IR corpus that scripts/gc/gc_root_dominance_check.py gates on.
#
# This lives in a script rather than inline in the workflow so that the corpus
# CI checks and the corpus you check locally are the same corpus. The previous
# arrangement had the source list, the env knobs and the failure budget spelled
# out only in gc-root-dominance.yml, which made "reproduce the CI failure"
# mean "reread the YAML and retype it" -- and a retyped PERRY_GC_MOVING_LOOP_POLLS
# that gets dropped produces IR in which the bug is not expressible at all.
#
#   ./scripts/gc/gc_root_dominance_corpus.sh [OUTDIR] [--lowering shadow|native]
#
# Requires target/release/perry plus the runtime archives (see the workflow, or
# `cargo build --release -p perry -p perry-runtime-static -p perry-stdlib-static`).
#
# Exit status is non-zero if a listed source is missing, or
# if more than MAX_SKIPPED (= 0) of them fail to produce IR. A source that stops
# compiling is NOT allowed to pass quietly: it emits no IR, and IR that was
# never emitted reads to the checker exactly like IR with no violations in it.
# Nor is the corpus allowed to shrink, because "0 violations over 3 files" and
# "0 violations over 300 files"
# print the same verdict and mean opposite things.
#
# TWO LOWERINGS, and the corpus is not the same corpus for both (#7663)
# ---------------------------------------------------------------------
#   --lowering shadow   --target wasi: roots are `@js_shadow_slot_bind` calls.
#                       This is what `gc_root_dominance_check.py`'s default,
#                       `--stale-registers` and `--unrooted-allocas` modes read.
#                       The actual WASI platform lowering; native targets
#                       cannot select shadow frames.
#   --lowering native   native target: roots are `gc.statepoint` relocation
#                       bundles. The default on every other target since #7370.
#                       Read by `--statepoints`.
#
# The native arm needs one extra step, and it is the whole reason this was not a
# one-line flag. `--trace llvm` dumps what CODEGEN emitted, and codegen does not
# emit statepoints: it emits `ptr addrspace(1)` root allocas and a
# `gc "statepoint-example"` function attribute, and LLVM's
# `rewrite-statepoints-for-gc` turns those into safepoints later, inside the
# linker step (`perry-codegen/src/linker.rs`, `maybe_rs4gc_preprocess`). Measured
# on this corpus: the traced IR under the default lowering contains ZERO
# `gc.statepoint` instructions and ZERO `"gc-live"` bundles -- only the
# `declare` lines. So the native corpus is the traced IR PLUS the production
# rewrite, run here with the same pass string production uses.
#
# That pass string is single-sourced from the Rust
# (`STATEPOINT_REWRITE_PASSES`) and checked, not copied: a reproduction of a
# pipeline that has silently drifted is a corpus about nothing. The shared
# reader searches perry-codegen's Rust sources for the unique declaration, so
# moving the constant between modules cannot darken both corpus generators.
#
# THE CORPUS DOES NOT LINK, and that is load-bearing (#8810)
# ---------------------------------------------------------
# `--trace llvm` dumps what CODEGEN emitted, and codegen finishes long before
# the link line is assembled. Linking anyway made this corpus depend on the
# whole ext-wrapper/link stack -- and that dependency silently DELETED two of
# its subjects:
#
#   `PERRY_NO_AUTO_OPTIMIZE=1` (set in the loop below, deliberately) forbids
#   the specialized runtime/stdlib rebuild. The only two corpus sources that
#   import a node builtin -- `node-suite/net/gc/net-once-flags-rekey` (`node:net`)
#   and `node-suite/http2/gc/http2-pending-event-callback-rooting` (`node:http2`) --
#   therefore need a prebuilt `libperry_ext_{net,http}.a`, which the build
#   command above does NOT produce. perry auto-built each wrapper in its own
#   cargo invocation, cargo unified features per invocation, and the wrapper
#   ended up bundling a different tokio compilation than the prebuilt
#   `libperry_stdlib.a`. `compile/shared_tokio.rs` (deleted with tokio in the
#   final tokio lane) refused that pair at link time (#507/#7629) -- correctly
#   then. perry then exited non-zero AFTER writing
#   perfectly good IR, the loop counted a skip, and the two sources whose
#   names say they cover GC CALLBACK ROOTING contributed nothing to a gate
#   that exists to check exactly that.
#
# Not linking removes the failure mode rather than tolerating it: there is no
# link line to be wrong, no ext archive to be missing, and no stale
# `libperry_runtime.a` that could decide what this corpus contains. It is also
# what the compiler-output census does, for the same reason
# (`scripts/test/compiler_output_harness/repsel_census.py`), and it stops this
# script writing 152 executables of ~11 MB each that nothing ever reads.
#
# A source that stops LINKING is still a finding -- just not THIS gate's.
# The full tier's `scripts/parity.py --mode auto` compiles AND RUNS every
# program case under the shipping (auto-optimize) configuration, which is
# where a broken link line belongs. Codegen failures are unaffected: perry still exits non-zero, and
# the skip ratchet below still fails the run.

set -euo pipefail

OUTDIR="ir-corpus"
LOWERING="${LOWERING:-shadow}"
while [ "$#" -gt 0 ]; do
  case "$1" in
    --lowering)
      LOWERING="${2:-}"
      shift 2
      ;;
    --lowering=*)
      LOWERING="${1#--lowering=}"
      shift
      ;;
    -*)
      echo "error: unknown flag $1" >&2
      exit 2
      ;;
    *)
      OUTDIR="$1"
      shift
      ;;
  esac
done
case "$LOWERING" in
  shadow|native) ;;
  *)
    echo "error: --lowering must be 'shadow' or 'native' (got '$LOWERING')" >&2
    exit 2
    ;;
esac
PERRY_BIN="${PERRY_BIN:-target/release/perry}"

# Sources are chosen for the LOWERINGS they exercise, not for coverage of the
# language: every case in a `gc/` or `representation/` folder, plus the cases
# scripts/gc/gc_root_dominance_corpus.txt lists, which cover method receivers and
# static initialisers, inline-constructor `this`, literals built by long runs of
# element stores, computed and property reads, captures, dynamic dispatch,
# collection literals and loop regions.
LISTED="scripts/gc/gc_root_dominance_corpus.txt"

# How many sources may fail to compile. 0 is the measured truth on both
# lowerings: a skip is a finding, not a tolerance. A listed source that no longer
# exists fails before anything compiles.
MAX_SKIPPED="${MAX_SKIPPED:-0}"

if [ ! -x "$PERRY_BIN" ]; then
  echo "error: $PERRY_BIN not found or not executable." >&2
  echo "  cargo build --release -p perry -p perry-runtime-static -p perry-stdlib-static" >&2
  exit 2
fi

# --- the native arm's two prerequisites ------------------------------------
#
# Both are resolved BEFORE the compile loop, so a missing `opt` or a drifted
# pass string fails in one second rather than after ~100 compiles.

# The pass string, read out of the Rust rather than retyped here.
#
# `STATEPOINT_REWRITE_PASSES` is a `const` in perry-codegen precisely so that
# the coverage suite and production cannot drift (`inprocess.rs` says so). This
# corpus is a third consumer, and a shell script holding a fourth copy is how
# that promise ends. Extract it, and treat "not found" as a hard error: a
# corpus generated by a pass pipeline production stopped using is a corpus
# about nothing, and it would report a serene zero.
rs4gc_pass_string() {
  python3 scripts/check/read_statepoint_rewrite_passes.py
}

find_opt() {
  local candidate
  for candidate in \
      "${PERRY_LLVM_OPT:-}" \
      "${LLVM_SYS_231_PREFIX:-}/bin/opt" \
      /opt/homebrew/opt/llvm/bin/opt \
      /usr/local/opt/llvm/bin/opt; do
    if [ -n "$candidate" ] && [ -x "$candidate" ]; then
      printf '%s\n' "$candidate"
      return 0
    fi
  done
  if command -v opt >/dev/null 2>&1; then
    command -v opt
    return 0
  fi
  return 1
}

RS4GC_PASSES=""
OPT_BIN=""
if [ "$LOWERING" = "native" ]; then
  RS4GC_PASSES="$(rs4gc_pass_string)" || exit 2
  if ! OPT_BIN="$(find_opt)"; then
    echo "::error::no LLVM \`opt\` found. The native corpus needs it: codegen" >&2
    echo "emits pre-statepoint IR and \`rewrite-statepoints-for-gc\` is what" >&2
    echo "turns it into the lowering that ships. Set PERRY_LLVM_OPT or" >&2
    echo "LLVM_SYS_231_PREFIX, or install Homebrew LLVM." >&2
    exit 2
  fi
  echo "native lowering: $OPT_BIN  -passes='$RS4GC_PASSES'"
fi

shopt -s nullglob
sources=()
witness_rows="$(python3 scripts/gc/gc_corpus_sources.py)" || exit 2
while IFS="$(printf '\t')" read -r _ source_path; do
  sources+=("$source_path")
done <<< "$witness_rows"
while IFS= read -r source_path; do
  if [ ! -f "$source_path" ]; then
    echo "::error::$LISTED lists $source_path, which does not exist" >&2
    exit 2
  fi
  sources+=("$source_path")
done < "$LISTED"

rm -rf "$OUTDIR"
mkdir -p "$OUTDIR"

# The first line of a failed compile that looks like an error, for the skip
# report. A skip that names only the source is a finding you have to reproduce
# locally before you can read it at all -- which is how #8810's two skips went
# a release without anyone learning they were a link-line refusal.
first_error_line() {
  local log="$1"
  local line=""
  if [ -f "$log" ]; then
    line="$(grep -m1 -E '^[[:space:]]*(Error|error)[:[:space:]]' "$log" || true)"
    if [ -z "$line" ]; then
      line="$(grep -v '^[[:space:]]*$' "$log" | tail -1 || true)"
    fi
  fi
  printf '%.180s' "${line:-<no output>}"
}

compiled=0
skipped=0
skipped_names=()
opt_failed=0
opt_failed_names=()
scratch="$(mktemp -d)"
trap 'rm -rf "$scratch"' EXIT

for src in "${sources[@]}"; do
  # The whole path: two subjects may each have a case of the same name.
  name="${src#tests/parity/}"
  name="${name%.*}"
  name="${name//\//.}"
  rm -rf .perry-trace/llvm
  # PERRY_GC_MOVING_LOOP_POLLS=1 is what puts `js_gc_loop_safepoint` in the IR,
  # which is what the MOVING classification keys on. It is off by default
  # (#7161), so without it this corpus cannot express the bug at all.
  # Select the actual platform backend. WASI uses ILP32 bind calls.
  # Native targets have mandatory statepoints.
  # `--no-link` stops after codegen, which is where `--trace llvm` writes. See
  # the header: linking made this corpus depend on the ext-wrapper/link stack,
  # and that dependency deleted two subjects from it (#8810).
  target_args=()
  if [ "$LOWERING" = "shadow" ]; then target_args=(--target wasi); fi
  if ! env PERRY_GC_MOVING_LOOP_POLLS=1 \
           PERRY_NO_AUTO_OPTIMIZE=1 \
       "$PERRY_BIN" compile "$src" ${target_args[@]+"${target_args[@]}"} -o "$scratch/$name.o" --no-link --trace llvm \
       >"$scratch/compile.log" 2>&1; then
    skipped=$((skipped + 1))
    skipped_names+=("$name -- $(first_error_line "$scratch/compile.log")")
    continue
  fi
  emitted=0
  for ll in .perry-trace/llvm/*.ll; do
    out="$OUTDIR/${name}__$(basename "$ll")"
    if [ "$LOWERING" = "native" ]; then
      # The production rewrite. A module that `opt` refuses is SKIPPED rather
      # than copied through unrewritten: unrewritten IR parses fine and
      # contains no statepoints, so it would dilute the corpus with files the
      # checker reads as clean.
      if ! "$OPT_BIN" -passes="$RS4GC_PASSES" -S "$ll" -o "$out" 2>"$scratch/opt.err"; then
        rm -f "$out"
        opt_failed=$((opt_failed + 1))
        opt_failed_names+=("$(basename "$ll") -- $(head -1 "$scratch/opt.err")")
        continue
      fi
    else
      cp "$ll" "$out"
    fi
    emitted=1
  done
  if [ "$emitted" -eq 1 ]; then
    compiled=$((compiled + 1))
  else
    # Compiled but emitted no IR: --trace llvm is wired to codegen, so this
    # means codegen did not run (a fully cached build). Counting it as a
    # success would let a cache hit stand in for a check.
    skipped=$((skipped + 1))
    skipped_names+=("$name (no .ll emitted)")
  fi
done

files="$(find "$OUTDIR" -name '*.ll' | wc -l | tr -d ' ')"
echo "corpus ($LOWERING): $compiled/${#sources[@]} sources compiled, $skipped skipped, $files .ll files"
if [ "$skipped" -gt 0 ]; then
  printf '  skipped: %s\n' "${skipped_names[@]}"
fi
if [ "$opt_failed" -gt 0 ]; then
  printf '  rewrite failed: %s\n' "${opt_failed_names[*]}"
fi

# ★ The native arm's SUBJECT-LIVENESS assertion, and it belongs here rather
# than in the checker.
#
# `opt` exits 0 on a module with nothing to rewrite. If codegen ever stopped
# emitting `gc "statepoint-example"` -- a one-line target-gating change --
# every module would rewrite cleanly to itself, the corpus would contain zero
# safepoints, and `--statepoints` would have nothing to look at. The checker
# has its own `--min-statepoints` floor for that, but a corpus that KNOWS it is
# empty should say so at the point it was generated, not leave the diagnosis to
# a downstream floor whose message is about a different thing.
if [ "$LOWERING" = "native" ]; then
  sp="$(grep -ho 'gc\.statepoint\.p0(' "$OUTDIR"/*.ll 2>/dev/null | wc -l | tr -d ' ')"
  live="$(grep -ho '"gc-live"(' "$OUTDIR"/*.ll 2>/dev/null | wc -l | tr -d ' ')"
  echo "  statepoints: $sp   non-empty live bundles: $live"
  if [ "$sp" -eq 0 ] || [ "$live" -eq 0 ]; then
    echo "::error::the native corpus contains $sp statepoint(s) and $live live" >&2
    echo "bundle(s). The rewrite ran and produced nothing to check. Either" >&2
    echo "codegen stopped marking functions gc \"statepoint-example\", or" >&2
    echo "The native target did not select mandatory statepoints." >&2
    exit 1
  fi
fi

# --- every source must compile ----------------------------------------------
#
# Two-sided. Over budget is a regression; UNDER budget means the budget is
# stale and would silently absorb the next real failure, so it fails too and
# names the number to write down. With MAX_SKIPPED=0 the second arm is
# unreachable today -- it is what keeps the number honest if anyone ever
# raises it.
if [ "$skipped" -gt "$MAX_SKIPPED" ]; then
  echo "::error::$skipped of ${#sources[@]} sources failed to compile (budget: $MAX_SKIPPED)." >&2
  printf '  %s\n' "${skipped_names[@]}" >&2
  echo "Fix them. Raising MAX_SKIPPED hides a compiler regression from every" >&2
  echo "downstream floor in this script -- IR that was never emitted reads as" >&2
  echo "clean to the checker." >&2
  exit 1
fi
if [ "$skipped" -lt "$MAX_SKIPPED" ]; then
  echo "::error::only $skipped sources skipped, but MAX_SKIPPED is $MAX_SKIPPED." >&2
  echo "The budget is stale and would absorb the next real failure silently." >&2
  echo "Lower MAX_SKIPPED to $skipped in this file." >&2
  exit 1
fi
