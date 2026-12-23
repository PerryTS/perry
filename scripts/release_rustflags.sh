#!/usr/bin/env bash
# Source this in the build environment (inside Docker for Linux).
release_flags() {
  local target=${1:?expected a Rust target triple} root
  local flags=${RUSTFLAGS:-} cflags=${CFLAGS:-}

  # RUSTFLAGS replaces every .cargo/config.toml rustflags list. Keep the
  # runtime's unwind tables, CPU baseline and target-specific flags.
  case "$target" in
    *-linux-musl) flags+=" ${2:?expected the musl linker flags}" ;;
    *) flags+=" -C force-unwind-tables=yes -Z use-sync-unwind=yes" ;;
  esac
  case "$target" in
    *-linux-android) flags+=" -Z has-thread-local=yes -Z tls-model=global-dynamic" ;;
    x86_64-*) flags+=" -C target-cpu=x86-64-v3" ;;
  esac

  for root in "${HOME:-}" "${USERPROFILE:-}" "${CARGO_HOME:-}" "${RUSTUP_HOME:-}"; do
    [[ -n "$root" ]] || continue
    # Git Bash can spell HOME as /c/Users/... while rustc sees C:\Users\...
    if [[ "${RUNNER_OS:-}" == Windows ]]; then
      root=$(cygpath -w "$root")
    fi
    [[ " $flags " != *" --remap-path-prefix=$root=~ "* ]] || continue
    flags+=" --remap-path-prefix=$root=~"
    # ring includes registry paths in C debug sections even in release.
    if [[ "$target" != *-windows-msvc ]]; then
      cflags+=" -fdebug-prefix-map=$root=~"
    fi
  done
  export RUSTFLAGS="${flags# }"
  export CFLAGS="${cflags# }"
}
