#!/usr/bin/env bash
# The local edit-build-test round, always with the same packages, features and
# environment, so that no command throws away what another one built.
#
#   scripts/dev_build.sh                          # perry, the archives and their sidecars
#   scripts/dev_build.sh test perry-ext-http [filter]   # one crate's unit tests
#   scripts/dev_build.sh instr                    # the instrumented runtime and stdlib archives
#   scripts/dev_build.sh clone <built worktree>   # first, in a new worktree: start from its target
#   scripts/dev_build.sh clean                    # build, then delete what that build does not use
#
# Everything goes to target/perry-dev. The archives bundle perry-ext-http, -net,
# -ws, -zlib and -bcrypt, so those need no `-p` and no `--features`.
#
# `--no-incremental` before the command saves the 30 GB of the incremental cache,
# for a worktree that builds a tree once. The worktree remembers it; only `clean`
# changes it in a built one, and `--incremental` is the way back.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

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
export RUSTC_WRAPPER="$PWD/scripts/build/rustc_cutoff.py"
archives=(-p perry-runtime-static -p perry-stdlib-static)

# The analyzer takes about 25 s, and its result depends only on these files.
sidecars() {
  local manifest stamp="$out/.dev-sidecars" sums inputs
  manifest="$(ls -t "$out"/build/perry-runtime/*/out/realm-v1.json | head -1)"
  sums="$(shasum -a 256 "$out"/libperry_{runtime,stdlib}.a)"
  # The analyzer reads the instrumented archives too, and refuses those of older sources.
  [[ "$(cat "$stamp" 2>/dev/null)" == "$sums"* ]] || rm -f "$out"/libperry_*_instr.a*
  inputs="$sums
$(shasum -a 256 "$manifest" "$out/perry-gc-effects" scripts/gc_call_effects/*)"
  if [[ ! -f "$out/libperry_runtime.a.gc-effects" || "$inputs" != "$(cat "$stamp" 2>/dev/null)" ]]; then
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
  for name in wasm_host ext_{ads,argon2,better_sqlite3,bun,parcel_watcher,pdf,sharp}; do
    [[ ! -f "$out/libperry_$name.a" ]] || optional+=(-p "perry-${name//_/-}")
  done
  cargo build --profile perry-dev -p perry "${archives[@]}" ${optional[@]+"${optional[@]}"}
  # Alone: in the command above it would turn on regex features in the runtime.
  cargo build --quiet --profile perry-dev -p perry-gc-effects
  sidecars
}

# Renamed first: a cargo command that starts meanwhile sees whole units only.
clean() {
  local start="$out/.dev-clean" trash=target/.dev-trash used newest unit old
  touch "$start"
  # Cargo then touches the fingerprint of every unit of the build.
  CARGO_UNSTABLE_MTIME_ON_USE=true build
  if ! command -v lsof >/dev/null || [[ -n "$(lsof -t +D target 2>/dev/null; lsof -t +D target-instr 2>/dev/null)" ]]; then
    echo "dev_build.sh: a process has files open in target or target-instr (lsof +D target); nothing deleted" >&2
    exit 1
  fi
  used="$(find "$out"/build/*/*/fingerprint -type f -newer "$start")"
  [[ -n "$used" ]] || { echo "dev_build.sh: cargo marked no unit as used; nothing deleted" >&2; exit 1; }
  newest="$(ls -t "$out"/build/perry-runtime/*/out/realm-v1.json | head -1)"
  old=("$start")
  for unit in "$out"/build/*/*; do
    [[ ! -d "$unit" || "$used" == *"$unit/"* || "$newest" == "$unit/"* ]] || old+=("$unit")
  done
  [[ ! -e "$opted_out" || ! -d "$out/incremental" ]] || old+=("$out/incremental")
  [[ ! -d target-instr ]] || old+=(target-instr)
  rm -rf "$trash"
  mkdir "$trash"
  mv "${old[@]}" "$trash/"
  rm -rf "$trash"
  echo "dev_build.sh: deleted $((${#old[@]} - 1)) directories"
}

case "${1:-build}" in
  build) build ;;
  clean) clean ;;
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
    sed -n '2,17s/^# \{0,1\}//p' "$0" >&2
    exit 2
    ;;
esac
