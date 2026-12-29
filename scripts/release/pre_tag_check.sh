#!/usr/bin/env bash
# What to run before `git tag vX.Y.Z`: every gate of scripts/run_lint_gates.sh, and the
# few checks that no pull request compiles. .githooks/pre-push runs it for a push to main
# or of a tag. The release still waits for the full CI run and the simulator run
# (docs/src/contributing/releasing.md).
#
# Every check runs, and the failures are listed at the end.
#
# Usage:
#   ./scripts/release/pre_tag_check.sh             # the gates, a release-profile check, cargo-deny
#   ./scripts/release/pre_tag_check.sh --quick     # only the gates that compile nothing
#   ./scripts/release/pre_tag_check.sh --thorough  # adds the doc-tests run and the musl check

set -u
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"
cd "$REPO_ROOT"

mode="default"
case "${1:-}" in
    --quick) mode="quick" ;;
    --thorough) mode="thorough" ;;
    "") mode="default" ;;
    *)
        printf 'unknown flag: %s\nusage: %s [--quick|--thorough]\n' "$1" "$0" >&2
        exit 2
        ;;
esac

failures=()

step() {
    printf '\n\033[1;36m==>\033[0m %s\n' "$1"
}

run_check() {
    local label="$1"; shift
    step "$label"
    if "$@"; then
        printf '\033[1;32m   ok\033[0m: %s\n' "$label"
    else
        printf '\033[1;31m   FAIL\033[0m: %s\n' "$label"
        failures+=("$label")
    fi
}

if [[ "$mode" == "quick" ]]; then
    run_check "lint gates that compile nothing" env SKIP_COMPILE_GATES=1 ./scripts/run_lint_gates.sh
else
    run_check "lint gates" ./scripts/run_lint_gates.sh
    run_check "perry-doc-tests --lint docs/src" \
        cargo run --release --quiet -p perry-doc-tests -- --lint docs/src

    # The release profile takes the cfg paths of the shipped build; the gates use dev.
    run_check "cargo check --release --workspace" \
        cargo check --release --workspace \
            --exclude perry-ui-ios --exclude perry-ui-tvos \
            --exclude perry-ui-watchos --exclude perry-ui-visionos \
            --exclude perry-ui-android --exclude perry-ui-windows \
            --exclude perry-ui-gtk4

    # An optional tool: a contributor who lacks it is not stopped.
    if command -v cargo-deny >/dev/null 2>&1; then
        run_check "cargo deny check" cargo deny check licenses bans sources
    else
        printf '   skip: cargo-deny not installed (cargo install cargo-deny --locked)\n'
    fi
fi

# --thorough adds two more passes that catch Linux/musl-specific
# regressions and runtime Perry behavior that fmt + cargo check can't
# see (HIR rewrites, codegen routing, api-manifest gating).
if [[ "$mode" == "thorough" ]]; then
    # Run the macOS doc-test suite end-to-end with the same
    # --filter-exclude shape the Tests workflow uses. Catches
    # real Perry bugs (state desugar, WebView 1-arg routing,
    # api-manifest class lookup, etc.).
    run_check "perry-doc-tests run (--skip-xcompile, excl gallery)" \
        cargo run --release --quiet -p perry-doc-tests -- \
            --skip-xcompile --filter-exclude ui/gallery.ts

    # cargo check against musl. Catches `cfg(target_os = "linux")`
    # gates that should be `cfg(all(target_os = "linux", target_env = "gnu"))`
    # (e.g. RTLD_DEEPBIND, glibc-only libc constants). Only runs
    # if the musl target is installed — `rustup target add
    # x86_64-unknown-linux-musl` to enable.
    if rustup target list --installed 2>/dev/null | grep -q "^x86_64-unknown-linux-musl$"; then
        run_check "cargo check --target x86_64-unknown-linux-musl -p perry-runtime" \
            cargo check --release --target x86_64-unknown-linux-musl \
                -p perry-runtime -p perry-stdlib
    else
        printf '   skip: x86_64-unknown-linux-musl target not installed (rustup target add x86_64-unknown-linux-musl)\n'
    fi
fi

echo
if [[ ${#failures[@]} -eq 0 ]]; then
    printf '\033[1;32mAll pre-tag checks passed.\033[0m Safe to tag.\n'
    exit 0
fi

printf '\033[1;31mPre-tag checks FAILED:\033[0m\n'
for f in "${failures[@]}"; do
    printf '  - %s\n' "$f"
done
exit 1
