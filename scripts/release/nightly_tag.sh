#!/usr/bin/env bash
# Tag the commit of a nightly run before its builds start.
#
# Run by preflight of .github/workflows/release-packages.yml with GH_TOKEN,
# REPO, TAG and SHA set.
#
# GitHub refuses a tag or release made with GITHUB_TOKEN when the commit's
# .github/workflows/ files differ from the default branch, and that token cannot
# be given the permission. The builds take hours, so by their end main has often
# changed a workflow. At the start the commit is still main's tip, and once the
# tag exists the release needs no target commit.
set -euo pipefail
: "${REPO:?}" "${TAG:?}" "${SHA:?}"

if ! output=$(gh api --method POST "repos/$REPO/git/refs" \
     -f "ref=refs/tags/$TAG" -f "sha=$SHA" 2>&1); then
  printf '%s\n' "$output" >&2
  echo "::error::could not create nightly tag $TAG at $SHA. With HTTP 403 or 404, the workflow files of this commit differ from the default branch: start a new run from the current main." >&2
  exit 1
fi
echo "Tagged $SHA as $TAG"

# A nightly that fails keeps its tag, because a repeat of its failed jobs needs
# it. Remove such a tag once no repeat can follow: at least 3 days old and no
# release, draft or published. Nothing here may stop the nightly.
if ! tags=$(gh api --paginate "repos/$REPO/git/matching-refs/tags/nightly-v" --jq '.[].ref') ||
   ! released=$(gh api --paginate "repos/$REPO/releases?per_page=100" --jq '.[].tag_name'); then
  echo "::warning::could not list the nightly tags and releases; leftover tags stay."
  exit 0
fi
cutoff=$(date -u -d '3 days ago' +%Y%m%d)
while IFS= read -r ref; do
  old=${ref#refs/tags/}
  [[ "$old" =~ ^nightly-v[0-9]+\.[0-9]+\.[0-9]+-([0-9]{8})-r[0-9]+a[0-9]+-g[0-9a-f]{8}$ ]] || continue
  [ "${BASH_REMATCH[1]}" -le "$cutoff" ] || continue
  if grep -qxF -- "$old" <<< "$released"; then continue; fi
  if gh api --method DELETE "repos/$REPO/git/refs/tags/$old" --silent; then
    echo "Removed $old: its nightly published no release"
  else
    echo "::warning::could not remove leftover tag $old"
  fi
done <<< "$tags"
