#!/usr/bin/env bash
# The local edit-build-test round, always with the same packages, features and
# environment, so that no command throws away what another one built.
#
#   scripts/dev_build.sh                          # perry, the archives and their sidecars
#   scripts/dev_build.sh test perry-ext-http [filter]   # one crate's unit tests
#   scripts/dev_build.sh instr                    # the instrumented runtime and stdlib archives
#   scripts/dev_build.sh clone <built worktree>   # first, in a new worktree: start from its target
#   scripts/dev_build.sh clean                    # at every pause: build, then delete the rest
#
# Every build first deletes what the last three builds did not use
# (scripts/build/dev_prune.py).
#
# Start a new worktree with `clone`, and run `clean` whenever you stop editing.
# `clean` also deletes the incremental cache, more than half of a built worktree:
# a clone builds as fast as any other way, and the next edit of a crate is slow once.
# It deletes nothing while another build runs or a program from the worktree is open.
#
# Everything goes to target/perry-dev. The archives bundle perry-ext-http, -net,
# -ws, -zlib and -bcrypt, so those need no `-p` and no `--features`.
#
# `--no-incremental` before the command builds without the incremental cache,
# for a worktree that builds a tree once. The worktree remembers it; only `clean`
# changes it in a built one, and `--incremental` is the way back.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
source scripts/build/python3_on_windows.sh

out=target/perry-dev
opted_out="$out/.no-incremental"
choice=
case "${1:-}" in
  --incremental | --no-incremental) choice="$1"; shift ;;
esac
if [[ "${1:-}" == clone ]]; then
  exec python3 scripts/build/dev_target_clone.py "${2:?usage: dev_build.sh clone <built worktree>}" ${choice:+"$choice"}
fi

# Cargo keys its artifacts on these: one value for every command. RUSTFLAGS
# replaces the flags of .cargo/config.toml.
unset CARGO_INCREMENTAL RUSTFLAGS CARGO_TARGET_DIR
current=--incremental
[[ ! -e "$opted_out" ]] || current=--no-incremental
if [[ -n "$choice" && "$choice" != "$current" ]]; then
  if [[ -d "$out/build" && "${1:-}" != clean ]]; then
    echo "dev_build.sh: $out was built with $current; to change it: scripts/dev_build.sh $choice clean" >&2
    exit 2
  fi
  mkdir -p "$out"
  if [[ "$choice" == --no-incremental ]]; then touch "$opted_out"; else rm "$opted_out"; fi
  current="$choice"
fi
[[ "$current" == --incremental ]] || export CARGO_INCREMENTAL=0
if [[ -z "${LLVM_SYS_231_PREFIX:-}" && -d /opt/homebrew/opt/llvm@23 ]]; then
  export LLVM_SYS_231_PREFIX=/opt/homebrew/opt/llvm@23
fi
lib=lib ext=.a
if [[ "${OS:-}" == Windows_NT ]]; then
  # Windows starts no wrapper by its `#!` line.
  unset RUSTC_WRAPPER
  lib='' ext=.lib
else
  # The wrapper serves this profile only when asked to; by itself it is for `lane`.
  export RUSTC_WRAPPER="$ROOT/scripts/build/rustc_cutoff.py" PERRY_RUSTC_CUTOFF_DEV=1
fi
archives=(-p perry-runtime-static -p perry-stdlib-static)

# The analyzer takes about 25 s, and its result depends only on these files.
sidecars() {
  local manifest stamp="$out/.dev-sidecars" sums inputs
  manifest="$(ls -t "$out"/build/perry-runtime/*/out/realm-v1.json | head -1)"
  sums="$(shasum -a 256 "$out/${lib}perry_"{runtime,stdlib}"$ext")"
  # The analyzer reads the instrumented archives too, and refuses those of older sources.
  [[ "$(cat "$stamp" 2>/dev/null)" == "$sums"* ]] || rm -f "$out/$lib"perry_*_instr"$ext"*
  inputs="$sums
$(shasum -a 256 "$manifest" "$out/perry-gc-effects" scripts/gc_call_effects/*)"
  if [[ ! -f "$out/${lib}perry_runtime$ext.gc-effects" || "$inputs" != "$(cat "$stamp" 2>/dev/null)" ]]; then
    rm -f "$stamp"
    GC_EFFECTS_PARALLEL=1 GC_EFFECTS_BIN="$PWD/$out/perry-gc-effects" \
      scripts/gc_call_effects/sidecars.sh "$out"
    printf '%s\n' "$inputs" > "$stamp"
  fi
}

build() {
  # An optional archive that was built here once stays fresh. In this command:
  # alone, its features would build another runtime.
  local name optional=()
  for name in wasm_host ui_windows ext_{argon2,better_sqlite3,bun,parcel_watcher,sharp}; do
    [[ ! -f "$out/${lib}perry_$name$ext" ]] || optional+=(-p "perry-${name//_/-}")
  done
  cargo build --profile perry-dev -p perry "${archives[@]}" ${optional[@]+"${optional[@]}"}
  # Alone: in the command above it would turn on regex features in the runtime.
  cargo build --quiet --profile perry-dev -p perry-gc-effects
  sidecars
}

case "${1:-build}" in
  build)
    python3 scripts/build/dev_prune.py
    build
    ;;
  clean)
    python3 scripts/build/dev_prune.py
    build
    python3 scripts/build/dev_prune.py clean
    ;;
  test)
    crate="${2:?usage: dev_build.sh test <crate> [filter]}"
    shift 2
    cargo test --profile perry-dev --lib -p "$crate" -- "$@"
    ;;
  instr)
    [[ -x "$out/perry-gc-effects" ]] || { echo "dev_build.sh: run scripts/dev_build.sh first" >&2; exit 1; }
    if [[ "$(uname -s)" == Darwin && ! -d target-instr ]]; then
      # An APFS clone: the third-party crates are the same in both graphs.
      mkdir target-instr
      cp -cRp "$out" target-instr/
      # CMake refuses a cache that names another directory.
      rm -f target-instr/perry-dev/build/*/*/out/build/CMakeCache.txt
    fi
    # instr_runtime.sh copies every archive it finds there. The wrappers
    # hold no runtime, so theirs are the ordinary ones.
    mkdir -p target-instr/perry-dev
    rm -f target-instr/perry-dev/libperry_* "$out"/libperry_*_instr.a*
    for wrapper in "$out"/libperry_ext_*.a; do
      [[ ! -f "$wrapper" ]] || cp "$wrapper" target-instr/perry-dev/
    done
    PERRY_INSTR_PACKAGES=runtime GC_EFFECTS_BIN="$PWD/$out/perry-gc-effects" \
      scripts/build/instr_runtime.sh '' perry-dev
    ;;
  *)
    sed -n '2,/^set /s/^# \{0,1\}//p' "$0" >&2
    exit 2
    ;;
esac
