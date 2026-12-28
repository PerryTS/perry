# Contributing to Perry

Thanks for your interest in Perry. This document covers everything you need to land a PR — what to build, how to test, and what the review flow looks like.

For building and installing Perry as a user, see [README.md](README.md#installation). For runtime/compiler architecture, see [docs/src/contributing/architecture.md](docs/src/contributing/architecture.md); agent and contributor traps are in [AGENTS.md](AGENTS.md). This file is about *contributing*, not using.

## Ways to contribute

All of these are welcome and none are ranked:

- **Fix a bug.** Check the [issue tracker](https://github.com/PerryTS/perry/issues), especially [`good first issue`](https://github.com/PerryTS/perry/labels/good%20first%20issue) and [`help wanted`](https://github.com/PerryTS/perry/labels/help%20wanted).
- **Close a TypeScript parity gap.** Every program case that does not match `node --experimental-strip-types` is listed in [`tests/parity/snapshots/`](tests/parity/snapshots/); make one pass, then drop its entry as [`tests/parity/README.md`](tests/parity/README.md) describes (snapshots are regenerated on Linux, not by hand).
- **Add a platform backend or widget.** See "Adding a native UI widget" in [docs/src/contributing/architecture.md](docs/src/contributing/architecture.md).
- **Improve docs or examples.** Everything under [`docs/src/`](docs/src/) and [`docs/examples/`](docs/examples/) is fair game.
- **Report an issue.** File one even if you don't have a fix — reproducers are themselves a contribution.

Not sure where to start? Open a [Discussion](https://github.com/PerryTS/perry/discussions) and describe what you'd like to work on; we'll help you scope it.

## Building from source

Prerequisites match what CI installs — see [`.github/workflows/test.yml`](.github/workflows/test.yml) for the authoritative list. In short:

| Component | Version | Needed for |
|---|---|---|
| Rust | nightly pinned in [`rust-toolchain.toml`](rust-toolchain.toml) | Everything. `rustup` installs or selects the pinned toolchain automatically when Cargo runs from the checkout; the runtime's exception transport needs nightly-only unwind-table flags, so `stable` does not build it. |
| Rust nightly + `rust-src` | latest | tvOS / watchOS cross-compile only (`-Zbuild-std`) |
| Node.js | see [`.node-version`](.node-version) | Parity tests (`scripts/parity.py`). Use that exact version: the runner refuses any other, because Node's output is the expected output. |
| C linker | any | Linking compiled binaries (`xcode-select --install` / `build-essential` / MSVC) |
| **libclang** | any | `bindgen`, via the `libsqlite3-sys` build script. Without it the build dies with `Unable to find libclang`. Debian/Ubuntu: `libclang-dev`; Fedora: `clang-devel`; Arch: `clang`. If it lives somewhere non-standard, point at it with `LIBCLANG_PATH=/path/to/dir` (and, if bindgen then can't find `stdarg.h`, `BINDGEN_EXTRA_CLANG_ARGS="-isystem /path/to/clang/<ver>/include"`). |
| clang | ≥ 15 | Perry's own LLVM codegen shells out to `clang -c`. Separate from the linker above — see the [installation guide](docs/src/getting-started/installation.md). `perry doctor` verifies it. |

Platform-specific extras — only required if you're touching that backend:

- **macOS UI** (`perry-ui-macos`): Xcode Command Line Tools
- **iOS / tvOS / watchOS**: Xcode + matching SDKs; `rustup target add aarch64-apple-ios-sim`
- **Android** (`perry-ui-android`): Android NDK (`$ANDROID_NDK_HOME` or `$ANDROID_HOME/ndk/*`); `rustup target add aarch64-linux-android`
- **Linux UI** (`perry-ui-gtk4`): `libgtk-4-dev libadwaita-1-dev libpulse-dev pkg-config` (Xvfb for headless UI tests)
- **Windows UI** (`perry-ui-windows`): MSVC (`ilammy/msvc-dev-cmd` or a `vcvars64.bat` session)

Build the default (platform-independent) workspace and run the affected crates'
fast unit tests:

```bash
cargo build --release
./scripts/test_affected_crates.sh --base origin/main
```

The runner includes committed, staged, and unstaged paths relative to the base
revision; stage new files before running it because untracked paths are
ignored. Use `--dry-run` to inspect its per-crate Cargo commands, or set
`PERRY_TEST_BASE` to change the default base. It mirrors CI's
`scripts/ci/ci_test_scope.py` selection and unit-target filtering, and builds on
every core unless `CARGO_BUILD_JOBS` is set. It deliberately skips integration
tests under `crates/*/tests/`; CI runs those through its scoped and nightly
jobs. Never replace it with `cargo test --workspace`: Perry's per-crate feature
sets must remain isolated.

For a faster inner loop, use `cargo check -p perry` (correctness only),
`cargo build -p perry` (the `perry-dev` profile; `--profile dev` for the plain
debug build), `make build-dev` (a debug build through Blaze), or `make build-prod` (opt-level 3 with
ThinLTO and parallel codegen). The
`.a` static archives now come from dedicated wrapper crates — build them with
`cargo build --profile prod -p perry-runtime-static -p perry-stdlib-static` when you
need `libperry_{runtime,stdlib}.a`, then write their GC-effects sidecars with
`scripts/gc_call_effects/sidecars.sh target/prod` — `perry` refuses to link
workspace archives without them. See `docs/src/contributing/building.md` for
the full dev/prod profile guide and the slim `--features dev-cli` CLI (#5422).

The full README [Development](README.md#development) section has more `cargo run` recipes (HIR dumps, per-crate rebuilds).

`scripts/parity.py` never builds. It runs `PERRY_BIN` (default
`target/release/perry`) against the archives in `PERRY_RUNTIME_DIR` (default:
the binary's directory), so rebuild first whenever compiler, runtime, stdlib or
extension sources changed; a stale binary passes against the old code.

## Making changes

### What goes in a PR

- One logical change. Small PRs land faster. If you find yourself writing "also, I fixed …", split.
- Tests. New behavior needs a test; a bug fix needs a regression test. For compiler changes, add a `.ts` program case under its subject in [`tests/parity/`](tests/parity/README.md). For runtime/stdlib, `#[test]` in the relevant crate.
- **A new test file must be registered in its suite's registry, or it will not run.** Most suites glob their inputs, but some read an explicit list — a feature probe needs an entry in `tests/features/feature_matrix.toml`, a compiler-output fixture needs an entry in `benchmarks/gates/compiler_output/workloads.toml`, and a Rust test file below a suite root needs a `mod` declaration. An unregistered file is not a failing test, it is *no test at all*: your PR goes green having run nothing. `python3 scripts/check/check_test_registration.py` catches this in `lint` in under a second; `--list` names every registry. Full page: [`docs/src/testing/test-registration.md`](docs/src/testing/test-registration.md).
- Docs where user-visible. New CLI flags, new perry.toml fields, new stdlib APIs → update [`docs/src/`](docs/src/).

### What does NOT go in a PR (maintainer handles these at merge)

- **Do not bump `[workspace.package] version`** in `Cargo.toml`.
- **Do not edit `CHANGELOG.md`**; it is frozen. Write a `changelog.d/` fragment instead.

Perry releases frequently — often several patch versions between a PR being opened and merged. If contributors bump the version on their branch, those bumps conflict on merge day through no fault of the contributor. The maintainer folds version + changelog metadata in when landing your PR, so it always matches the actually-shipped release.

### Commit messages

We loosely follow [Conventional Commits](https://www.conventionalcommits.org/) — not enforced, but you'll see `feat:` / `fix:` / `docs:` / `chore:` / `refactor:` prefixes in the log. Match that style and your PR reads better in the changelog. A good commit message answers "why" more than "what"; the diff already shows what.

`git config blame.ignoreRevsFile .git-blame-ignore-revs`, once per clone, makes `git blame` skip the commits that only reformat code.

### Claiming an issue

Comment on the issue saying you'd like to take it. We'll assign it to you. If you go quiet for a week or two, we may un-assign to let someone else pick it up — no hard feelings, just keeping the board moving.

## Running CI's checks locally

Turn on the pre-push hook once per clone:

```bash
git config core.hooksPath .githooks
```

On every push, to any branch, it runs `rustfmt` over the `.rs` files the push
changes, `cargo clippy` over the crates they belong to, and
`scripts/check/check_thread_locals.py`, which refuses a new raw `thread_local!` in a
crate linked with the runtime. A push that fails any check is refused. Pushes to `main` or a `v0.5.*` tag also run
`scripts/release/pre_tag_check.sh`. `PERRY_PRE_PUSH_CLIPPY=0 git push` skips Clippy, and
`git push --no-verify` skips the hook entirely. It is a fast subset; the
commands below are the full check.

Most red PRs come from gates that `cargo build` never looks at — a file
that crossed the 2000-line cap, fmt drift, or an unbarriered GC store site.
The authoritative local mirror of CI's `lint` job is:

```bash
BASE_SHA=origin/main ./scripts/run_lint_gates.sh
```

It derives its command list from `.github/workflows/test.yml` at run time, so
it cannot drift from what CI does, and it also covers the `warnings` and
`check` tiers. `--list` prints the set without running it, `--self-test`
proves the extraction still works, and `SKIP_COMPILE_GATES=1` drops the
compiling tiers while its summary line says they were skipped. It needs
PyYAML, which only the workflow pins:
`python3 -m pip install PyYAML==6.0.2`.

`./scripts/release/pre_tag_check.sh --quick` is the legacy fast subset — the
no-compile gates in seconds rather than minutes, which is the right tool for
a tight loop. Without `--quick` it also runs the docs linter, `cargo check`,
Clippy, and `cargo deny` when installed. It is not the full job; the line
above is, and a fast run must not stand in for a full one.

Both print every failure in one pass rather than one per push.

Behavioral changes (HIR, codegen, runtime) also need the conformance suite,
which diffs compiled programs byte-for-byte against Node:

```bash
python3 scripts/parity.py run language typescript --mode fast   # ~4,600 cases; a compiler PR runs them in 12 shards
python3 scripts/parity.py run node-suite/<module> --mode auto   # a subject your change owns (parity-scoped)
./scripts/test/run_doc_tests.sh                          # Compile + run every docs/examples/*.ts
```

What CI runs on a PR versus after a merge versus before a release is one
policy file, `scripts/ci/ci_plan.py` (`python3 scripts/ci/ci_plan.py --table`);
[docs/src/testing/ci-tiers.md](docs/src/testing/ci-tiers.md) explains the
three tiers. The single required status check is `pr-gate`. Apply the
`run-extended-tests` label to a PR to run the full tier and the satellite GC /
perf gates on it before merge.

**Use the Node version pinned in `.node-version`, not whatever you have.**
Node is the oracle the suite diffs against, so its version is a correctness
input: on a Node too old for a test, *node* fails, the harness classifies the
test `node_fail`, and it is dropped from the run instead of going red. CI sat
on Node 22 while the suite grew Node 24/26 features and hid 14 tests that way.

Any PR touching `crates/` also needs a `changelog.d/<PR-number>-<slug>.md`
fragment; see [changelog.d/README.md](changelog.d/README.md). Released fragments
move to `changelog/vX.Y.Z/` at release time — they are archived, never deleted.

**Never cancel the CI run of the PR you are about to merge.** Cancelling other
runs to free capacity is fine and expected on a 20-slot org. Cancelling the run
of the PR being merged is not, because a cancelled job is neither a pass nor a
failure, and two separate protections go quiet at once:

* **`pr-gate` never reports**, so the single required context is absent rather
  than red. That is what invites the admin bypass, and the bypass is what lands
  the change.
* **The changelog fragment stops being required.** That check is a step inside
  the `lint` job, conditioned on `github.event_name == 'pull_request'`, so a
  cancelled `lint` skips it silently — the PR merges with no fragment, and the
  omission is invisible until the release notes are cut weeks later and the
  change simply is not in them.

The gate logic itself is correct and does not need changing: `gate` in
`.github/workflows/test.yml` runs `if: always()` and treats `failure` **and**
`cancelled` as failures, precisely so a cancelled dependency cannot read as
green. Every incident here has been a bypass of a working gate, so resist the
urge to "fix" the gate.

Both failure modes were observed on the same day. #9169 merged with `lint`
failing and five jobs cancelled; its gap shards never ran and it broke method
dispatch and property lookup on `main` for four and a half hours (#9247).
Separately, #9215, #9230 and #9235 each merged with `lint` **cancelled** — all
three touched `crates/`, none carried a fragment, and the work is consequently
absent from its release notes.

**Before merging, check that `pr-gate` is present and passing — not that
nothing is red.** Those are different assertions, and only the first one is
worth anything. `CANCELLED` is neither a pass nor a failure, and a gate that
never ran is *absent from the status list altogether*, so both states read as
clean under any check that looks for failures. `pr-gate: pass` is a positive
statement that the fan-in ran and every dependency was `success` or `skipped`;
"0 failing" is satisfied just as well by a PR whose gate never executed. The
same hole exists one level up for release automation: require the gate's
conclusion to be `success`, since a skipped or absent required context also
satisfies "not failing".

UI doc-tests launch real windows. On headless hosts, wrap in `xvfb-run -a` (Linux) or rely on `PERRY_UI_TEST_MODE=1` which auto-exits after one frame.

## Asking questions

- **Bug**: [open an issue](https://github.com/PerryTS/perry/issues/new/choose) — the template asks for Perry version, target, host OS, and a minimal repro.
- **Feature request**: [open an issue](https://github.com/PerryTS/perry/issues/new/choose) with the "feature request" template.
- **Open-ended question, design discussion, "is Perry right for my use case"**: [start a Discussion](https://github.com/PerryTS/perry/discussions).
- **Security issue**: email `ralph@skelpo.com` directly; please don't file a public issue for anything exploitable.

## Code of Conduct

Participation is governed by the [Code of Conduct](CODE_OF_CONDUCT.md) — tl;dr: be kind, assume good faith, disagree in the open on technical merits. Reports go to `ralph@skelpo.com`.

## License

Perry is MIT-licensed. By contributing, you agree your contributions are licensed under the same terms. We do not require a CLA or DCO sign-off.
