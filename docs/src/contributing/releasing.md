# Releasing Perry

For the maintainer who publishes a version. A release is cut from one fixed commit: CI tests and
builds it, publishes the npm packages, and creates the tag last. Until the npm step nothing is
public, so a failure before it costs nothing.

```bash
npm run publish:release     # tests, builds, publishes to npm, then creates the tag and the GitHub release
npm run publish:status      # shows the commit, the run and the packages
```

Never create the tag or the GitHub release by hand, and never move a tag.

## 1. Prepare the candidate

Start from a clean checkout of the current `main`:

```bash
git fetch origin
git rev-list --count HEAD..origin/main       # must print 0
git status --short                          # must print nothing
BASE_SHA=origin/main scripts/run_lint_gates.sh
npm ci --ignore-scripts --no-audit --no-fund
npm run test:scripts
```

The version stands in one place, `[workspace.package]` of `Cargo.toml`. If it already has a tag, move
to the next one with `scripts/release/set_version.sh <version>`, which also refreshes the lock files.
Other pull requests do not change it. Then make a branch for the release:

```bash
VERSION=0.x.y                                        # the version in Cargo.toml
git ls-remote --tags origin "refs/tags/v$VERSION"    # must print nothing
git switch -c "release/v$VERSION"
git push -u origin "release/v$VERSION"
```

Move the release notes from `changelog.d/` into the folder of this version, on the same branch, so
that the tag contains them ([how the notes
work](https://github.com/PerryTS/perry/blob/main/changelog.d/README.md)):

```bash
./scripts/release/cut_release_notes.sh --fold "v$VERSION" --dry-run   # what would move
./scripts/release/cut_release_notes.sh --fold "v$VERSION"             # moves and commits
python3 scripts/check/check_changelog_archive.py
git push
```

## 2. Test it

A release needs two test runs. It starts them itself if they are missing, but start them now to save
the wait:

```bash
gh workflow run test.yml --ref "release/v$VERSION" -f tier=full
gh workflow run compiler-runtime.yml --ref "release/v$VERSION" -f suite=simctl-tests
```

The release accepts only runs on the exact commit: `full-suite-gate` must have passed in the first,
and the simulator suite in the second. A green pull request or a green run on `main` does not count.
[CI tiers](../testing/ci-tiers.md) says what the full tier has. If something is red for a reason
outside the candidate, repair it on `main` first; do not publish past it.

Later merges to `main` do not matter. Change the branch only for a fix that blocks the release, and
test again.

For a major or minor version, also try by hand what CI does not:

| Platform | Try |
|---|---|
| macOS, Windows | The installed archive on arm64 and x86-64 |
| Linux | The packaged `perry` on the oldest supported glibc, and a compiled program on Alpine |
| visionOS, tvOS, watchOS | An app in the simulator |
| Android | An APK on an emulator |
| Web | `perry compile --target web docs/examples/ui/counter.ts -o demo/` in a browser |
| Home-screen widgets | `--target widgetkit` |

An iOS or tvOS example can run without a person. With `PERRY_UI_TEST_MODE=1` the app draws one
frame, writes a picture and exits:

```bash
perry compile --target ios-simulator docs/examples/ui/counter.ts -o counter.app
xcrun simctl boot "iPhone 15"
xcrun simctl install booted counter.app
SIMCTL_CHILD_PERRY_UI_TEST_MODE=1 \
  SIMCTL_CHILD_PERRY_UI_SCREENSHOT_PATH=/tmp/counter-ios.png \
  xcrun simctl launch --console booted com.example.counter
```

## 3. Publish

Run `npm run publish:release`. Your machine only needs `gh` with a login: it starts the workflow and
checks the public packages. There is no `npm login`, no npm token and no 2FA, because GitHub proves
its identity to npm by itself.

- The platform packages go first and `@perryts/perry` last, so nobody can install a version that is
  not complete.
- If one build fails, nothing is published.
- The tag exists only after npm serves every package with the same bytes that CI built.
- After an interruption before the tag, start it again on the same commit. Packages that are already
  public are skipped if their bytes are equal; otherwise the release needs a new version.
- After the tag, the workflow updates Homebrew, APT, winget and the build workers. Watch these too:
  they do not block.
- After a stable release, move `main` to the next version with
  `scripts/release/set_version.sh <version>` in a pull request. No nightly is built until then, because
  it would count as older than the release.

### Settings on npm

Each package must exist on npm and name this repository as its publisher. The packages are in
`scripts/release/publish/constants.mts`, and a new one must be created by hand once, because npm
cannot set a publisher for a name that does not exist.

- provider: GitHub Actions
- organization/repository: `PerryTS/perry`
- workflow filename: `release-packages.yml`
- environment: none
- allowed action: **`npm publish`**

npm permits only one trusted publisher per package, so do not add another workflow or an
environment.

### Scan by Socket

`npm run publish:release -- --socket-scan` sends each package to Socket before it is published, and
stops if its policy says `error`. It needs the repository secret `SOCKET_API_TOKEN`. Without the
option the run records that it was skipped.

## The signature of `perry update`

`perry update` installs a release only if `<archive>.update.json` is there and its Ed25519 signature
fits a public key that is compiled into the CLI. The signature covers the key id, version, platform,
file name, HTTPS address, SHA-256 and size. A release that has only `*.sha256` files must be
installed by hand.

GitHub needs these settings before a release:

| Name | Kind | Value |
|---|---|---|
| `PERRY_CLI_UPDATE_PUBLIC_KEYS` | repository variable | `[{"key_id":"...","public_key":"<base64, 32 bytes>"}]` |
| `PERRY_CLI_UPDATE_KEY_ID` | repository variable | The key that signs |
| `PERRY_CLI_UPDATE_SIGNING_KEY` | protected secret | Its base64 seed of 32 bytes |

Without the secret or the key id the workflow fails instead of publishing an unsigned manifest. To
change the key, keep the old public key in the list, sign with the new `key_id`, and remove the old
one once the oldest supported CLI knows the new one. The workflow signs with
`perry updater sign-cli-manifest`.

## Nightly builds

`release-packages.yml` also runs each night from `main` and publishes a GitHub prerelease with
archives for all platforms. It does not wait for the full tests, and does not touch npm, Homebrew,
APT or winget. `npm run publish:nightly` makes one from your branch, which must be pushed.

### Nightly jobs without a runner

GitHub cancels a job that gets no machine in about 15 minutes, and that fails the nightly.
macOS arm64 machines are the scarce ones, so one job alone asks for one: the `aarch64-apple-darwin`
leg of `build`, which also packages the macOS arm64 and iOS cross bundles.
`release-retry.yml` then repeats the failed jobs, up to three attempts, if this was the only reason.
It does nothing when a job failed for another reason, a person cancelled the run, a newer nightly
exists, or a job that publishes already ran. It never repeats a stable release. To see what it would
decide:

```bash
python3 scripts/release/release_retry.py --repo PerryTS/perry --run-id <run id>
```

`gh workflow disable release-retry.yml` turns it off. A wait timer on the environment
`release-retry` gives you time to stop each repeat.

## A release that is overdue

All tests look at `main`, but users install what is on npm. So one check compares them every day,
and opens an issue when the published version is too old, when `main` is too far ahead, or when the
packages on npm do not all have the same version. The limits are in
`scripts/ci/npm_publish_freshness.json`. It fails when it cannot read npm.

```bash
python3 scripts/ci/check_npm_publish_freshness.py --dry-run         # reads npm, writes no issue
```

## When a release goes wrong

| What happened | What to do |
|---|---|
| A test or build failed before npm | Repair it on `main`, make the branch again, test again. The version is still free |
| A published program is broken | Publish a new patch version. npm versions and tags cannot be changed |
| A step after the tag failed | Run the failed jobs again. Or start `release-packages.yml` with `existing_tag=vX.Y.Z`, and add `publish_npm=true` only if the npm step must run again |
| npm is complete, but the GitHub release has no files | Start `release-packages.yml` with `existing_tag=vX.Y.Z` and `assets_from_run=<run id>` of the run that built them. It builds nothing, and attaches only files whose bytes equal those on npm |
