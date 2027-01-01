#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
BASE="${PERRY_TEST_BASE:-origin/main}"
DRY_RUN=false

usage() {
  echo "Usage: $0 [--base REV] [--dry-run]"
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --base)
      [[ $# -ge 2 ]] || { echo "error: --base requires a revision" >&2; exit 2; }
      BASE="$2"
      shift 2
      ;;
    --dry-run)
      DRY_RUN=true
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "error: unknown argument: $1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

source "$ROOT/scripts/build/python3_on_windows.sh"
for tool in git python3 cargo sort grep sed env; do
  command -v "$tool" >/dev/null 2>&1 || { echo "error: required tool not found: $tool" >&2; exit 127; }
done

cd "$ROOT"
BASE_COMMIT="$(git rev-parse --verify --quiet --end-of-options "$BASE^{commit}")" || {
  echo "error: invalid base revision: $BASE" >&2
  exit 2
}

changed_files="$(git diff --name-only "$BASE_COMMIT" -- | LC_ALL=C sort -u)"
scope="$(printf '%s\n' "$changed_files" | python3 scripts/ci/ci_test_scope.py | tr -d '\r')"

echo "Changed files since $BASE:"
printf '%s\n' "$changed_files"
echo "Packages in test scope:"
printf '%s\n' "$scope"
if [[ -z "$scope" ]]; then
  echo "No crates affected by this diff -- nothing to test."
  exit 0
fi

run() {
  printf '+ '
  printf '%q ' "$@"
  printf '\n'
  "$DRY_RUN" || "$@"
}

# A failed test aborts, so it deletes nothing itself.
source "$ROOT/scripts/build/test_temp_dir.sh"

if printf '%s\n' "$scope" | grep -qx 'perry-runtime'; then
  run cargo test --lib -p perry-runtime
fi

rest="$(printf '%s\n' "$scope" | sed '/^perry-runtime$/d' | python3 scripts/ci/ci_test_scope.py --with-tests --targets | tr -d '\r')"
echo "Crates with unit tests in scope:"
printf '%s\n' "$rest"
while read -r package targets; do
  [[ -n "$package" ]] || continue
  case "$targets" in
    '--lib --bins') run cargo test --lib --bins -p "$package" ;;
    '--bins') run cargo test --bins -p "$package" ;;
    *) echo "error: unexpected targets for $package: $targets" >&2; exit 1 ;;
  esac </dev/null # A test reading stdin must not consume the next package.
done <<< "$rest"
