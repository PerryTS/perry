# CI tiers

What CI runs on a pull request, after a merge and before a release. Read it to understand a red
check, or before you add a job.

Everything is in one workflow, `.github/workflows/test.yml`. Its first job asks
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

| job | pr | sweep | full |
|---|:-:|:-:|:-:|
| `lint` | always | yes | yes |
| `check` | yes | yes | yes |
| `warnings` | yes | yes | yes |
| `cargo-test` | yes | yes | yes |
| `cargo-test-perry` |  |  | yes |
| `gap-suite` | 12x, compiler paths only | 12x | 12x |
| `wasi-execution` | yes | yes | yes |
| `web-runtime-browser` | yes | yes | yes |
| `web-doc-examples` | yes | yes | yes |
| `gc-call-effects` | yes | yes | yes |
| `gc-stress` | 1x pr | 4x all | 4x all |
| `e2e-scoped` | yes |  |  |
| `parity-scoped` | yes |  |  |
| `security-audit` | deps only | yes | yes |
| `apple-ui-check` | UIKit paths only | yes | yes |
| `windows-build` |  | yes | yes |
| `windows-arm64-build` |  | yes | yes |
| `compiler-output-regression` |  | yes | yes |
| `repsel-census` |  | yes | yes |
| `harmonyos-smoke` |  | yes | yes |
| `binary-size` |  |  | yes |
| `parity` |  |  | yes |
| `test262` |  |  | yes |
| `compile-smoke` |  |  | yes |
| `native-abi-evidence-packet` |  |  | yes |
| `drizzle-mysql-smoke` |  |  | yes |
| `ink-link-smoke` |  |  | yes |
| `effect-basic-smoke` |  |  | yes |
| `doc-tests` |  |  | yes |

This table is printed by `python3 scripts/ci/ci_plan.py --table`, and `lint` fails when the copy is
old. The first check of all, `tokio-ban`, runs on every pull request.

The files that you change make the **pr** tier smaller:

- **Only documentation, benchmarks or packaging** (`NON_CORE_GLOBS` in `ci_plan.py`): only `lint`
  runs. `docs/examples/` does not count as documentation, because those are programs.
- **Anything that can change the compiler, the runtime or a test:** all jobs, without the ones
  below.
- **A manifest or lock file:** also `security-audit`.
- **What the UIKit backends are built from:** also `apple-ui-check`.
- **Program cases:** `parity-scoped` runs the ones you changed and those of the source you changed,
  by the table in `scripts/ci/test_owners.py`. Source that belongs to no subject, such as the
  compiler or the heap, runs all of `language/` and `typescript/` in `gap-suite`.
- **Rust tests:** `cargo-test` runs the unit tests of the changed crates, and of `perry-stdlib` when
  the runtime changes. `e2e-scoped` runs the suites under `crates/*/tests/` that your diff names.

If the list of files cannot be read, everything runs. If the plan fails, the gate fails.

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

Job names start with the name of their suite, as in `docs-check / build-and-validation`. Scripts
find jobs by these names, so do not rename them; `scripts/ci/check_actions_topology.py` checks it.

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

- **Add it to `ci_plan.py`**, with its tiers. Branch protection does not change: `pr-gate` fails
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

`tests/tooling/infrastructure/test_actions_plan.py` checks these rules.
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
