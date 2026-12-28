# Test Structure

> External suites are organized by purpose under `tests/`; Rust implementation
> tests and native Cargo integration tests remain with their owning crates.
> **A test's assertion decides its layer. Each suite keeps its oracle and
> execution interface; a pull request runs the gates it owns.**

## Where a test goes

Ask what the assertion needs to see.

| The assertion is… | It is… | It lives in |
|---|---|---|
| what a program prints or exits with, and Node can produce it | a program diffed against Node | `tests/parity/<subject>/` |
| the same, but only meaningful under a GC mode | a `.ts` program run by the GC matrix | a `gc/` or `representation/` folder of its subject, modes declared in its header |
| what Perry prints for a Perry-only API | a `.ts` program with committed expected output | `tests/parity/perry/<api>/` |
| an internal invariant: rooting, layout, ordering, allocation, private state | a Rust unit test | beside the code |
| the shape of emitted IR or lowered HIR | a Rust test | beside the lowering code where it can be; `crates/<crate>/tests/` when it needs the crate's public API |
| a diagnostic, stderr, a compile failure, CLI output, determinism | a Rust test that runs the `perry` binary | `crates/perry/tests/` |
| ECMAScript spec conformance | a Test262 case | the pinned corpus; never hand-written |

A Rust test whose only assertion is stdout that Node prints identically is a
parity case in the wrong language. A parity case built to observe something the
runtime keeps internal is a unit test in the wrong suite. `crates/*/tests/`
suites run on a pull request only when the diff selects them, so coverage that
must gate every change belongs beside the code or in `tests/parity/`.

## External suite organization

The [testing index](../../../tests/README.md) is the shared entry point for
`tests/{parity,compat,features,integration,tooling,coverage,fixtures}`. These
families centralize external suites without merging their oracles or replacing
Cargo and specialized runners. Rust unit tests remain beside implementation;
native Cargo integration suites remain in their owning crate's `tests/`.

The physical layout and logical identities are separate. Parity subject IDs,
feature identities and upstream compatibility pins stay stable across moves.
The logical `test-files` suite reads retained top-level program fixtures from
`tests/fixtures/programs/` and keeps bare IDs and its snapshot subject name.
This compatibility interface preserves existing witnesses while native-only
oracles and fixture semantics are handled explicitly, not rebaselined by a move.

## Layout

```text
tests/parity/
  node-suite/<module>/   one Node core module, named as Node names it
  language/<area>/        JavaScript semantics: object, string, json, regex,
                          promise, class, iterator, bigint, intl, …
  typescript/<feature>/   TypeScript-only syntax: enum, namespace, decorators,
                          parameter properties, …
  perry/<api>/            Perry-only APIs and globals
  npm/<package>/          a package compiled through perry.compilePackages
  <any subject>/gc/              a stale-root or collector witness
  <any subject>/representation/  a value-representation witness
  <any subject>/fixtures/        files a case reads or imports; never a case
  expected/<same path>    committed output where Perry intentionally differs
```

The folder decides everything: which subject owns a case, which lanes run it and
which snapshot judges it. The name decides nothing, so it states what the case
checks (`array/push-while-iterating.ts`), without a suite prefix or an issue
number; the issue belongs in the header comment, beside the reason.

A case that exists to drive an optimization path still lives under the
subject whose behavior it observes. Its purpose belongs in its header, not in
its directory.

Every program under a subject is a case, whatever its extension (`.ts`, `.cts`,
`.mts`, `.js`, `.cjs`, `.mjs`), except below `fixtures/` and `node_modules/`.
Node uses the extension to select the module mode. Case ids omit
TypeScript-family suffixes and keep the JavaScript ones.

`tests/parity/compile-smoke.txt` retains standalone TypeScript compilation for
relocated legacy entries. The existing smoke selector combines its checked
paths with top-level `tests/fixtures/programs/*.ts`, sorting by basename to preserve shard
assignment. Missing, duplicate or escaping manifest paths fail selection. Basenames must
also be unique because CI names its output and result markers by basename.
Add a relocated `.ts` entry there when it already participates in compile
smoke; a parity skip does not imply a compile-smoke skip.

`scripts/gc/gc_repsel_matrix.sh` runs every case in a `gc/` or `representation/`
folder on every collector arm (`scripts/gc/gc_corpus_sources.py` lists them), so
putting a case there is its registration. The GC root-dominance check compiles the
same folders plus the paths of `scripts/gc/gc_root_dominance_corpus.txt`.

The WASI runner's `gap` suite and `scripts/wasi/wasi_ir_check.sh` name a fixed sample
of cases by id.

`expected/` mirrors the test's path and is looked up by it alone.

## One program-parity runner

One runner, `scripts/parity.py`, judges every program case. It
takes subjects or paths, runs cases in parallel, and judges each one the same
way: compiled, run, and compared with Node on stdout, stderr and exit status
after one normalization profile. The compile mode is a flag: `--mode fast`
against a prebuilt compiler, `--mode auto` with auto-optimize, which is what
users ship, `--mode web`, which compiles a page directory with `--target web` and runs its
`perry-host.js` under Node, and `--mode web-legacy`, which compiles with
`--target web-legacy` and runs the emitted page under Node through
`scripts/test/parity_web_host.cjs`.

Each subject carries one snapshot per platform and mode of its cases that do
not pass. The snapshot is checked in both directions: a new failure is red,
and so is a listed case that starts passing. A crash is a defect, never a
snapshot entry.

Cases that bind ports, spawn processes or order timers share the machine like
any other. When such a case gets a verdict other than the one its snapshot
expects, it runs again alone after the others, and only that run counts. The
summary names the cases that passed only alone, with their first verdict.
Two cases that name the same fixed port never run together, because the client
of one could reach the server of the other and still pass. Prefer `listen(0)`; a
constant that holds a fixed port needs `port` in its name to be recognized.

| Replaced | By |
|---|---|
| `run_parity_tests.sh`, `run_gap_tests.sh`, `node_suite_run.py` | `parity.py run` |
| `gap_snapshot.json`, `gap_snapshot.py` | per-subject snapshots, `parity.py run --update` |
| `known_failures.json` and `parity_known_failures.py` | the same snapshots; a second per-test list for the same cases judges them twice |
| `threshold.json` category floors, `node_suite_baseline.json` per-module floors | the same snapshots; a floor lets passing cases hide which case regressed |
| `parity_report_merge.py`, `parity_matrix_trend.py` | `parity.py` reading several reports |
| two normalization profiles | one |

Every snapshot entry carries `issue`, `added`, `category` and `reason`;
`--update` writes a new entry as `untriaged` for review to fill in. A case that is nondeterministic is
listed as such, by name; it is never absorbed into a margin on a floor.

## What a pull request runs

A table, `scripts/ci/test_owners.py`, maps source paths to subjects, in the shape
of `SOURCE_SUITE_MAP` in `scripts/ci/ci_e2e_scope.py`; the `parity-scoped` job
runs what it selects. Its self-test fails on a row that matches no tracked file
or names a subject that does not exist. A path no row owns is cross-cutting.

| The pull request touches… | Program cases it runs |
|---|---|
| a test case or its expected output | that case |
| a file in a subject that is not a case (`fixtures/`), or its snapshot | that subject |
| source owned by one or more subjects | those subject directories |
| a compiled source no subject owns: compiler, heap, object model; a shared helper in `tests/fixtures/programs/` | `language/` and `typescript/`, in fast mode (`gap-suite`) |
| no source and no test | none |

A pull request does not run the other folders. A change that breaks a case
outside the folders it selects shows in the next sweep (every folder but
`node-suite/`, fast mode) or nightly (every case, auto mode); when a path turns
out to reach a subject its row does not name, add the subject to the row.
Rust suites keep their own selection (`scripts/ci/ci_test_scope.py`,
`scripts/ci/ci_e2e_scope.py`).

## Transition

`tests/fixtures/programs/` still holds programs that need a UI target, a device or
an interactive terminal; they keep their bare ids and the `test-files` snapshot
subject, and `lint` refuses new files there. `tests/parity/compile-smoke.txt`
covers their standalone compilation. Some suites in `crates/perry/tests` still
duplicate what a program case prints; those become cases.
