#!/usr/bin/env bash
# Compare the app-pattern kernels built by the default driver with Node.
# Feature selection generates an installer object. The linker discards
# unreachable sections of the runtime built by the workflow.
#
# Usage:
#   scripts/test/auto_opt_app_patterns.sh              # every kernel except the skips
#   scripts/test/auto_opt_app_patterns.sh promise_all_chains   # named kernels only
#
# Environment:
#   PERRY_BIN   perry binary to test (default: target/release/perry)
#   NODE_BIN    node oracle (default: node)

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT"

PERRY_BIN="${PERRY_BIN:-$ROOT/target/release/perry}"
NODE_BIN="${NODE_BIN:-node}"
KERNEL_DIR="$ROOT/benchmarks/app-patterns/kernels"

# `PERRY_NO_AUTO_OPTIMIZE` would defeat the entire point of this gate, and it is
# set by several sibling scripts and CI jobs. Refuse rather than inherit it.
if [[ -n "${PERRY_NO_AUTO_OPTIMIZE:-}" ]]; then
  echo "error: PERRY_NO_AUTO_OPTIMIZE is set; this gate tests the auto-optimize path." >&2
  exit 2
fi

# Kernels excluded from the gate, one `name:reason` per line. An entry that
# names a kernel which no longer exists FAILS below — the same rule
# `scripts/gc/gc_root_dominance_allowlist.json` uses, so a fixed kernel cannot keep
# its exemption by inertia.
#
# EMPTY IS THE INTENDED STEADY STATE. `promise_all_chains` was the only entry;
# #7497 fixed it (the `globalThis` builtin lookup read its receiver out of a root
# and only then allocated the key, so every `Promise.resolve` inside a wide
# combinator was a chance to deref retired from-space). Every array expansion
# below is guarded on `${#…[@]}` because macOS ships bash 3.2, where `set -u`
# makes `"${EMPTY[@]}"` an "unbound variable" error — an empty skip list must
# leave the gate RUNNING, not abort it before the first kernel.
SKIPS=()

# Require all three inputs on the same invocation. A compiler status
# message or a different archive on the final link cannot prove selection.
check_link() {
  awk -v expected="$2" '
    /\[link\] invoking:/ {
      archive = installer = strip = 0
      for (i = 1; i <= NF; i++) {
        if ($i ~ /(^|\/)libperry_runtime[^\/]*[.]a$/) {
          if ($i != expected) exit 1
          archive++
        }
        if ($i ~ /(^|\/)_perry_feature_installs[.]o$/) installer = 1
        if ($i == "-Wl,--gc-sections" || $i == "-Wl,-dead_strip" || $i == "-dead_strip") strip = 1
      }
      if (archive == 1 && installer && strip) matched = 1
    }
    END { if (!matched) exit 1 }
  ' "$1"
}

if [[ "${1:-}" == "--self-test" ]]; then
  tmp="$(mktemp)"
  trap 'rm -f "$tmp"' EXIT
  archive=/w/target/release/libperry_runtime.a
  link="[link] invoking: cc -o /tmp/k /tmp/k.o"
  installer=/tmp/_perry_feature_installs.o
  echo "$link $installer $archive -Wl,--gc-sections" >"$tmp"
  check_link "$tmp" "$archive" || { echo "self-test: valid link rejected" >&2; exit 1; }
  for bad in "" "built $installer $archive -Wl,--gc-sections" \
      "$link $archive -Wl,--gc-sections" "$link $installer $archive" \
      "$link $installer /stale/libperry_runtime.a -Wl,--gc-sections" \
      "$link $installer $archive /stale/libperry_runtime.a -Wl,--gc-sections"; do
    echo "$bad" >"$tmp"
    if check_link "$tmp" "$archive"; then
      echo "self-test: accepted invalid link '$bad'" >&2
      exit 1
    fi
  done
  echo "self-test ok: checked archive identity, feature installer and section stripping"
  exit 0
fi

export PERRY_RUNTIME_DIR="${PERRY_RUNTIME_DIR:-$(dirname "$PERRY_BIN")}"
archive="$PERRY_RUNTIME_DIR/libperry_runtime.a"

if [[ ! -x "$PERRY_BIN" ]]; then
  echo "error: perry binary not found at $PERRY_BIN (set PERRY_BIN)" >&2
  exit 2
fi
if ! command -v "$NODE_BIN" >/dev/null 2>&1; then
  echo "error: node oracle '$NODE_BIN' not found (set NODE_BIN)" >&2
  exit 2
fi

# The oracle version is a CORRECTNESS INPUT, not an incidental toolchain
# detail — CLAUDE.md is explicit, and node patch releases change observable
# output (error-message text, `v8` heap fields). Every kernel here is diffed
# byte for byte against this node, so a mismatched one silently turns the
# comparison into a different experiment. `scripts/gc/gc_repsel_matrix.sh` refuses
# on the same grounds; do the same rather than quietly measuring the wrong pin.
if [[ -f "$ROOT/.node-version" ]]; then
  pinned_node="$(tr -d '[:space:]' < "$ROOT/.node-version")"
  running_node="$("$NODE_BIN" --version | sed 's/^v//')"
  if [[ -n "$pinned_node" && "$running_node" != "$pinned_node" ]]; then
    echo "error: node oracle is v$running_node but .node-version pins $pinned_node." >&2
    echo "       Every kernel's stdout is diffed against this node, so the two must" >&2
    echo "       agree. Install the pinned version or point NODE_BIN at it." >&2
    exit 2
  fi
fi

all_kernels=()
for f in "$KERNEL_DIR"/*.ts; do
  all_kernels+=("$(basename "$f" .ts)")
done
if [[ ${#all_kernels[@]} -eq 0 ]]; then
  echo "error: no kernels found in $KERNEL_DIR" >&2
  exit 2
fi

skip_names=()
if [[ ${#SKIPS[@]} -gt 0 ]]; then
  for entry in "${SKIPS[@]}"; do
    skip_names+=("${entry%%:*}")
  done
fi

# A skip entry that matches nothing is a failure, not a no-op.
rotted=0
if [[ ${#skip_names[@]} -gt 0 ]]; then
  for name in "${skip_names[@]}"; do
    found=0
    for k in "${all_kernels[@]}"; do
      [[ "$k" == "$name" ]] && found=1
    done
    if [[ $found -eq 0 ]]; then
      echo "error: skip entry '$name' matches no kernel in $KERNEL_DIR — delete its line." >&2
      rotted=1
    fi
  done
fi
[[ $rotted -eq 0 ]] || exit 1

requested=("$@")
selected=()
if [[ ${#requested[@]} -gt 0 ]]; then
  selected=("${requested[@]}")
else
  for k in "${all_kernels[@]}"; do
    skip=0
    if [[ ${#skip_names[@]} -gt 0 ]]; then
      for name in "${skip_names[@]}"; do
        [[ "$k" == "$name" ]] && skip=1
      done
    fi
    [[ $skip -eq 1 ]] || selected+=("$k")
  done
fi

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

failures=0
echo "auto-optimize app-pattern gate: ${#selected[@]} kernel(s), perry=$PERRY_BIN"
echo

for name in "${selected[@]}"; do
  src="$KERNEL_DIR/$name.ts"
  if [[ ! -f "$src" ]]; then
    echo "FAIL  $name — no such kernel at $src"
    failures=$((failures + 1))
    continue
  fi

  out="$WORK/$name"
  log="$WORK/$name.compile.log"
  # `-v` makes the driver echo the linker command line, which is the only
  # first-hand evidence of WHICH runtime archive the binary actually links.
  if ! "$PERRY_BIN" -v "$src" -o "$out" >"$log" 2>&1; then
    echo "FAIL  $name — compile failed:"
    sed 's/^/        /' "$log" | tail -30
    failures=$((failures + 1))
    continue
  fi

  if ! check_link "$log" "$archive"; then
    echo "FAIL  $name ? expected $archive, the feature installer and section stripping on one link line."
    grep -F '[link] invoking:' "$log" | tail -3 || true
    failures=$((failures + 1))
    continue
  fi
  if [[ ! -s "$archive" ]]; then
    echo "FAIL  $name — link named $archive but it is missing or empty."
    failures=$((failures + 1))
    continue
  fi

  actual="$("$out" 2>&1)" && perry_status=0 || perry_status=$?
  expected="$("$NODE_BIN" --experimental-strip-types "$src" 2>&1)" && node_status=0 || node_status=$?

  if [[ $node_status -ne 0 ]]; then
    echo "FAIL  $name — the NODE oracle exited $node_status; the comparison would be"
    echo "        vacuous. Check the pinned node in .node-version."
    echo "$expected" | sed 's/^/        /' | tail -10
    failures=$((failures + 1))
    continue
  fi
  if [[ $perry_status -ne 0 ]]; then
    echo "FAIL  $name — the compiled binary exited $perry_status"
    echo "$actual" | sed 's/^/        /' | tail -10
    failures=$((failures + 1))
    continue
  fi
  if [[ "$actual" != "$expected" ]]; then
    echo "FAIL  $name — output differs from node"
    echo "        perry: $actual"
    echo "        node : $expected"
    failures=$((failures + 1))
    continue
  fi

  echo "PASS  $name  ($archive)"
done

echo
if [[ ${#SKIPS[@]} -gt 0 ]]; then
  for entry in "${SKIPS[@]}"; do
    echo "SKIP  ${entry%%:*} — ${entry#*:}"
  done
else
  echo "SKIP  (none — every kernel in $KERNEL_DIR is gated)"
fi

if [[ $failures -gt 0 ]]; then
  echo
  echo "$failures kernel(s) failed under the auto-optimize link."
  exit 1
fi
echo
echo "OK: every selected kernel linked the selected runtime and feature installer"
echo "    and matched the node oracle byte for byte."
