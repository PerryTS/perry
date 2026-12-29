# Contributing to Perry

What you need to know to get a pull request merged. To install and use Perry, see the [README](README.md).

## Ways to contribute

- **Fix a bug.** See the [issues](https://github.com/PerryTS/perry/issues), and among them [`good first issue`](https://github.com/PerryTS/perry/labels/good%20first%20issue) and [`help wanted`](https://github.com/PerryTS/perry/labels/help%20wanted).
- **Make a program behave as in Node.** [`tests/parity/snapshots/`](tests/parity/snapshots/) lists every test program that does not. Make one pass and remove its entry, as [`tests/parity/README.md`](tests/parity/README.md) describes.
- **Add a widget or a platform.** See [Adding a widget](docs/src/contributing/architecture.md#adding-a-widget).
- **Improve the documentation**, in [`docs/src/`](docs/src/), or its examples in [`docs/examples/`](docs/examples/).
- **Report a problem.** A small program that shows it helps, also without a fix.

To take an issue, write a comment on it. If you do not know where to start, open a [discussion](https://github.com/PerryTS/perry/discussions).

## Build and test

[Building from source](docs/src/contributing/building.md) has what to install and the commands. In short:

```bash
cargo build -p perry -p perry-runtime-static -p perry-stdlib-static
scripts/gc_call_effects/sidecars.sh target/perry-dev
./scripts/test_affected_crates.sh --base origin/main
```

[Architecture](docs/src/contributing/architecture.md) says which crate does what, and [AGENTS.md](AGENTS.md) lists the mistakes that compile, pass on your machine and break later. Read the second one before you change the compiler or the runtime.

## What goes in a pull request

- **One change.** Small ones are merged faster.
- **A test.** A fix needs a test that fails without it. A program compared with Node goes in [`tests/parity/`](tests/parity/README.md), and a rule of the implementation goes beside the code; [Test structure](docs/src/testing/test-structure.md) has the details. Some suites run only the files on a list: `python3 scripts/check/check_test_registration.py` tells you when yours is missing.
- **Documentation**, if users see the change: a command line option, a `perry.toml` field, an API.
- **A note for the release**, if you touch `crates/`: a file `changelog.d/<number of the pull request>-<short name>.md`. See [its README](changelog.d/README.md).

Do not change the version in `Cargo.toml`: whoever makes the release does it. Do not edit `CHANGELOG.md`, which is frozen.

Begin commit messages with `feat:`, `fix:`, `docs:`, `chore:` or `refactor:`, and say why, not only what. `git config blame.ignoreRevsFile .git-blame-ignore-revs` makes `git blame` skip commits that only change the format.

## Checks

Turn on the hook that runs before each push. It checks the format, Clippy and the thread-locals of the crates you changed:

```bash
git config core.hooksPath .githooks
```

Most red pull requests fail a check that `cargo build` does not make, such as the format or the size of a file. This runs all of them, exactly as CI does:

```bash
python3 -m pip install PyYAML==6.0.2
BASE_SHA=origin/main ./scripts/run_lint_gates.sh
```

`SKIP_COMPILE_GATES=1` leaves out the slow ones while you work. A change to the compiler or the runtime also needs the programs:

```bash
export PERRY_BIN=target/perry-dev/perry                         # otherwise target/release/perry
python3 scripts/parity.py run language typescript --mode fast   # large; CI splits it
python3 scripts/parity.py run node-suite/<module> --mode auto   # one Node module
./scripts/test/run_doc_tests.sh                                 # the examples in the documentation
```

Use the Node version of `.node-version`. Its output is the expected one, so another version gives wrong results, and the runner refuses it.

The examples open real windows. On Linux without a screen, put `xvfb-run -a` in front.

CI runs a part of its tests on a pull request, and the rest after the merge and at night: see [CI tiers](docs/src/testing/ci-tiers.md). The label `run-extended-tests` runs everything on your pull request.

## Before merging

**Check that `pr-gate` is there and has passed**, not that nothing is red. A cancelled job is not a failure, and a check that never ran is not on the list at all, so both look clean. For the same reason, never cancel the CI run of the pull request you are about to merge: `pr-gate` is then missing, and the check for the release note does not run either.

## Asking questions

- **Bug**: [open an issue](https://github.com/PerryTS/perry/issues/new/choose) — the template asks for Perry version, target, host OS, and a minimal repro.
- **Feature request**: [open an issue](https://github.com/PerryTS/perry/issues/new/choose) with the "feature request" template.
- **Open-ended question, design discussion, "is Perry right for my use case"**: [start a Discussion](https://github.com/PerryTS/perry/discussions).
- **Security issue**: email `ralph@skelpo.com` directly; please don't file a public issue for anything exploitable.

## Code of Conduct

Participation is governed by the [Code of Conduct](CODE_OF_CONDUCT.md) — tl;dr: be kind, assume good faith, disagree in the open on technical merits. Reports go to `ralph@skelpo.com`.

## License

Perry is MIT-licensed. By contributing, you agree your contributions are licensed under the same terms. We do not require a CLA or DCO sign-off.
