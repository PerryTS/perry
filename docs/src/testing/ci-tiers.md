# CI tiers

What CI runs on a pull request, after a merge and before a release. Read it to understand a red
check, or before you add a job.

Everything is in one workflow, `.github/workflows/test.yml`. Its first job, `plan`, asks
`scripts/ci/ci_plan.py` which jobs to run:

| Tier | When | Its result |
|---|---|---|
| **pr** | Each push to a pull request | `pr-gate`, **the only required check** |
| **sweep** | After merges to `main`, and every two hours | `main-gate` |
| **full** | Every night, version tags, by hand, and pull requests with the label `run-extended-tests` | `full-suite-gate`, which a [release](../contributing/releasing.md) waits for |

A pull request runs a part, so a change can break something that shows only in the next sweep or at
night. That is the price of a short wait: the organisation has 20 machines at a time, 5 of them
macOS.

## Which jobs run

| Jobs | On a pull request | sweep | full |
|---|---|:-:|:-:|
| `lint` | always | yes | yes |
| `docs` | `README.md`, `docs/*`, `scripts/check/check_docs.py`, `crates/perry-doc-tests/*` | yes |  |
| `zizmor` | `.github/*` | yes |  |
| `security-audit`, `security-audit-soak`, `security-audit-config` | `Cargo.lock`, `Cargo.toml`, `*/Cargo.toml`, `deny.toml`, `rust-toolchain.toml`, `package.json`, `package-lock.json`, `.npmrc`, `external-tools.json`, `.github/dependabot.yml`, `.github/workflows/*`, `.github/actions/*`, `scripts/deps/*`, `scripts/check/dependency-soak-is-current.mts`, `scripts/check/external-tools-are-valid.mts`, `npm/*`, `.claude/*` |  | yes |
| `check` | what `perry`, `perry-stdlib` is built from; `docs/api/*`, `docs/src/api/*`, `scripts/regen_api_docs.sh` | yes | yes |
| `clippy` | any crate that builds on Linux; `scripts/check/check_auto_optimize_features.sh` | yes | yes |
| `warnings` | any crate that builds on Linux | yes | yes |
| `windows-check` | what `perry-runtime`, `perry-stdlib` is built from | yes | yes |
| `cargo-test` | changed crates, the crates that use them, and those whose unit tests read a changed file | yes | yes |
| `e2e-scoped` | changed suites of `crates/*/tests/` |  |  |
| `parity-scoped` | folders of `test_owners.py` |  |  |
| `gap-suite-build`, `gap-suite-build-instr` | when a job below links it | yes | yes |
| `gap-suite` | compiler folders of `test_owners.py` | 12x | 12x |
| `gc-stress` | what `perry`, `perry-runtime-static`, `perry-stdlib-static` is built from; `scripts/gc/*` | 4x | 4x |
| `gc-call-effects-linux` | what `perry-runtime-static`, `perry-stdlib-static`, `perry-gc-effects` is built from; `scripts/gc_call_effects/*` | yes | yes |
| `gc-call-effects` | `crates/perry-gc-effects/*`, `scripts/gc_call_effects/*` | yes | yes |
| `wasi-execution-p1`, `web-runtime-browser`, `web-doc-examples` | what `perry`, `perry-runtime-static`, `perry-stdlib-static` is built from; `crates/*wasi*`, `crates/*wasm*`, `crates/*component*`, `crates/perry-wit/*`, `scripts/wasi/*`, `tests/integration/wasi/*`, `tests/integration/wasm/*`, `tests/integration/harnesses/wasi*`, `tests/web-runtime/*`, `tests/web-doc-examples/*`, `docs/examples/*`, `scripts/check/web_runtime_size_budget.py` | yes | yes |
| `wasi-native`, `wasi-component-units`, `wasi-execution`, `wasi-components`, `wasi-p1-host` | `crates/*wasi*`, `crates/*wasm*`, `crates/*component*`, `crates/perry-wit/*`, `scripts/wasi/*`, `tests/integration/wasi/*`, `tests/integration/wasm/*`, `tests/integration/harnesses/wasi*` | yes | yes |
| `apple-ui-check` | what `perry-ui-ios`, `perry-ui-tvos`, `perry-ui-visionos`, `perry-ui-watchos` is built from; `crates/perry-ui-macos/*` | yes | yes |
| `ui-check` | `crates/perry-ui/*`, `crates/perry-ui-android/*`, `crates/perry-ui-gtk4/*` | yes | yes |
| `windows-build` | `crates/perry-ui-windows*` | yes | yes |
| `windows-arm64-build`, `compiler-output-regression`, `repsel-census`, `harmonyos-smoke` | no | yes | yes |
| `cargo-test-perry` | no |  | 8x |
| `parity`, `test262` | no |  | 16x |
| `compile-smoke`, `native-abi-evidence-packet`, `drizzle-mysql-smoke`, `ink-link-smoke`, `effect-basic-smoke`, `doc-tests`, `binary-size` | no |  | yes |

This table is printed by `python3 scripts/ci/ci_plan.py --table`, and `lint` fails when the copy is
old. In a path, `*` also matches `/`.

On a pull request the changed files decide:

- **A crate** runs the jobs that build it, as `cargo metadata` knows them. `cargo-test` runs its unit
  tests and those of the crates that use it. A case or fixture that unit tests read, with
  `include_str!` for example, runs those tests too. Nobody keeps a list.
- **Program cases:** `parity-scoped` runs the ones you changed and those of the source you changed,
  by the table in `scripts/ci/test_owners.py`. Source that belongs to no subject, such as the
  compiler or the heap, runs all of `language/` and `typescript/` in `gap-suite`.
- **Rust suites:** `e2e-scoped` runs the ones under `crates/*/tests/` that your diff names.
- **Documentation, benchmarks, scripts and tooling** build no Perry (`QUIET` in `ci_plan.py`). `lint`
  tests the scripts, and `docs` checks the links and the code fences.
- **A file that no rule knows** runs every job that builds a crate. So does an unreadable list of
  files. If the plan fails, the gate fails.

To see what your branch runs:

```bash
git diff --name-only origin/main | python3 scripts/ci/ci_plan.py --event pull_request --changed-files -
```

## Running more

| What | How |
|---|---|
| The full tier and all GC and performance suites on a pull request | The label `run-extended-tests`. Use it for a change to the GC or code generation, and for Windows |
| The Claude Code bundle compared with Node | The label [`run-cc-parity`](https://github.com/PerryTS/perry/blob/main/tests/compat/cc-parity/README.md) |
| No release note for a change in `crates/` | The label `skip-changelog` |
| A tier on any branch | `gh workflow run test.yml --ref <branch> -f tier=full` |
| One suite | `-f suite=<name>` on its workflow, for example `gh workflow run compiler-runtime.yml -f suite=tls-budget` |

The workflows are **CI** (`test.yml`), **GC** (`gc.yml`), **Extended Tests**
(`compiler-runtime.yml`), **Repository** (`maintenance.yml`) and one per package that is published.
The list of suites of each is in its file. The expensive ones run on a schedule: see [Scheduled
suites](ci-gate-scheduling.md).

A job has the name of its suite, or starts with it, as in `gc-ratchet-report`. The two monitors of
[Scheduled suites](ci-gate-scheduling.md) find jobs by these names, so change them there too.

## Re-baselining the snapshots

The snapshots in `tests/parity/snapshots/` list the program cases that do not pass. A case that
starts to pass is red too. When `main` has changed for a good reason, take the reports of the CI run
that saw it, not of your computer:

```bash
gh run download <run-id> -p 'gap-suite-report-shard-*' -D /tmp/reports
python3 scripts/parity.py accept --platform linux --mode fast /tmp/reports/*/*.json
```

| Job | Artifact | Snapshots |
|---|---|---|
| `gap-suite` | `gap-suite-report-shard-*` | `linux-fast/` |
| `parity-scoped` | `parity-scoped-report` | `linux-auto/`, with `--mode auto` |
| `parity` | `parity-shard-*` | `linux-auto/`, with `accept /tmp/parity/*/latest.json` |

Then write an `issue` and a `reason` for each new entry. A crash is never accepted.

Windows has a run of its own, which only starts by hand:

```bash
gh workflow run test.yml --ref <branch> -f suite=windows-parity-snapshots
gh run download <run-id> -n windows-parity-snapshots -D /tmp/win-snap
cp -R /tmp/win-snap/. tests/parity/snapshots/
```

`test262` compares with `tests/compat/test262/baseline.json` in both directions too.
`scripts/test/test262_ratchet.py --update <reports>` writes it.

## Rules for a job

- **Add it to `ci_plan.py`**, with its tiers and what it builds, and to `needs` of `gate`. Branch protection does not change: `pr-gate` fails
  when a planned job failed, was cancelled, was skipped or is missing.
- **A job must be able to fail.** [AGENTS.md](https://github.com/PerryTS/perry/blob/main/AGENTS.md)
  lists four ways in which it cannot.
- **A time limit is not a goal.** When a job comes near it, make the build or the tests faster; do
  not raise the limit.
- **Runs of a pull request replace each other; runs of `main` do not.** GitHub keeps one running and
  one waiting run in a group, so a burst of merges is tested at its last commit. To find the cause
  of a red sweep, look between the commit of the sweep before and this one.

## Build caches

All Rust jobs use `.github/actions/perry-rust-cache`. The cache of the repository holds 10 GB, and a
pull request can only read what `main` saved, which gives these rules:

- **One job saves each kind of build.** It must run on `main` and on pull requests. Jobs with the
  same build read it, and need the same `runs-on` and the same `CARGO*`, `RUST*` and `CC*`
  variables, which are part of the key.
- **Nightly and scheduled jobs save nothing.** GitHub deletes what was used longest ago, so their
  entries would push out the ones that pull requests need.
- **A failed job saves too**, because its dependencies are good. The key has the week in it, so a
  bad entry lasts a week at most.
- **The time stamps of `rust-src` are fixed**, because Cargo compares them and would rebuild the
  standard library otherwise.
- **No sccache archives.** They filled the whole cache.

`tests/tooling/infrastructure/test_workflows.py` checks these rules.
`gh api repos/PerryTS/perry/actions/cache/usage` shows the size.

## Speed reports

`tak-performance` measures four commands of `perry` with [tak](https://crates.io/crates/tak-cli):
start, help, one compile and one check. `tak.toml` has them. It only reports. The series is stored
in Git notes under `refs/notes/tak`:

```bash
cargo install tak-cli@0.0.14 --locked
tak run --dry-run        # what would be measured
tak log --limit 10       # the last results
tak detect --no-gate     # the commits where the number of instructions changed
```

Counting instructions needs Linux and Valgrind. The speed of compiled programs is in
[benchmarks/](https://github.com/PerryTS/perry/blob/main/benchmarks/README.md).
