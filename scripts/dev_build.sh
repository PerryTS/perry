#!/usr/bin/env bash
# The local edit-build-test round, always with the same packages, features and
# environment, so that no command throws away what another one built.
#
#   scripts/dev_build.sh                          # perry, the archives and their sidecars
#   scripts/dev_build.sh test perry-ext-http [filter]   # one crate's unit tests
#   scripts/dev_build.sh instr                    # the instrumented runtime and stdlib archives
#   scripts/dev_build.sh clone <built worktree>   # first, in a new worktree: start from its target
#
# Everything goes to target/perry-dev. The archives bundle perry-ext-http, -net,
# -ws, -zlib and -bcrypt, so those need no `-p` and no `--features`.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

if [[ "${1:-}" == clone ]]; then
  exec python3 scripts/dev_target_clone.py "${2:?usage: dev_build.sh clone <built worktree>}"
fi

# Cargo keys its artifacts on these: one value for every command. RUSTFLAGS
# replaces the flags of .cargo/config.toml.
unset CARGO_INCREMENTAL RUSTFLAGS CARGO_TARGET_DIR
if [[ -z "${LLVM_SYS_231_PREFIX:-}" && -d /opt/homebrew/opt/llvm@23 ]]; then
  export LLVM_SYS_231_PREFIX=/opt/homebrew/opt/llvm@23
fi
export RUSTC_WRAPPER="$PWD/scripts/rustc_cutoff.py"
out=target/perry-dev
archives=(-p perry-runtime-static -p perry-stdlib-static)

# The analyzer takes about 25 s, and its result depends only on these files.
sidecars() {
  local manifest stamp="$out/.dev-sidecars" inputs
  manifest="$(ls -t "$out"/build/perry-runtime/*/out/realm-v1.json | head -1)"
  inputs="$(shasum -a 256 "$out"/libperry_*.a "$manifest" "$out/perry-gc-effects" scripts/gc_call_effects/*)"
  if [[ ! -f "$out/libperry_runtime.a.gc-effects" || "$inputs" != "$(cat "$stamp" 2>/dev/null)" ]]; then
    rm -f "$stamp"
    GC_EFFECTS_PARALLEL=1 GC_EFFECTS_BIN="$PWD/$out/perry-gc-effects" \
      scripts/gc_call_effects/sidecars.sh "$out"
    printf '%s\n' "$inputs" > "$stamp"
  fi
}

case "${1:-build}" in
  build)
    cargo build --profile perry-dev -p perry "${archives[@]}"
    # Alone: in the command above it would turn on regex features in the runtime.
    cargo build --quiet --profile perry-dev -p perry-gc-effects
    sidecars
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
    fi
    PERRY_INSTR_PACKAGES=runtime GC_EFFECTS_BIN="$PWD/$out/perry-gc-effects" \
      scripts/build_instr_runtime.sh '' perry-dev
    ;;
  *)
    sed -n '2,12s/^# \{0,1\}//p' "$0" >&2
    exit 2
    ;;
esac
