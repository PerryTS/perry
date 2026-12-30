# Testing in Perry

External test sources, metadata and resources live under `tests/`, organized
by purpose. This is the shared placement and command index, not a universal
runner: each suite keeps the execution interface and oracle it needs.
Rust unit tests remain beside their implementation; native Cargo integration
tests remain in `crates/<crate>/tests/`. Embedded tool self-tests stay with the
implementation they exercise.

## Find the right suite

| Purpose | Directory |
|---|---|
| Program output and exit parity | `tests/parity/{node-suite,language,typescript,perry,npm}/` |
| Upstream and package compatibility | `tests/compat/{node-core,test262,npm-sweep,cc-parity}/` |
| Language feature matrix | `tests/features/` |
| Compiler, CLI, runtime and platform integration | `tests/integration/` |
| Testing tools and gate regressions | `tests/tooling/` |
| `--target web` bundles in real browsers | `tests/web-runtime/` |
| FFI textual-coverage accounting | `tests/coverage/` |
| Shared resources and retained program fixtures | `tests/fixtures/` |

Integration keeps its release, E2E, linker, UI, Wasm and WASI namespaces.
Tooling separates parity, compatibility, coverage, feature, infrastructure,
publish, soak and documentation checks. Preserve these ownership groups when
adding tests; sharing one parent directory does not flatten their fixtures.

## Run the relevant checks

| Suite | Entry point |
|---|---|
| Program parity | `python3 scripts/parity.py run <subject> --mode fast` |
| Feature matrix | `python3 scripts/generate/gen_feature_matrix.py --check --perry-bin target/release/perry` |
| Compatibility radars | [Node-core](compat/node-core/README.md), [Test262](compat/test262/README.md), [npm](compat/npm-sweep/README.md) |
| Compiler scripts (C linking, package layouts, dylibs) | `PERRY_BIN=target/release/perry scripts/test/run_compiler_scripts.sh` runs all of `integration/compiler/` |
| Release integration | [Pinned release fixtures](integration/release/README.md) |
| Script regressions | `npm run test:scripts` |
| Web-runtime browser suite | `npm run test:web-runtime` ([requirements](../docs/src/testing/web-runtime.md#browser-suite)) |
| Coverage audit | `bash tests/coverage/audit.sh` |
| Layout regressions | `python3 tests/tooling/coverage/test_coverage_layout.py -v`, `python3 tests/tooling/features/test_feature_layout.py -v`, `python3 tests/tooling/compat/test_compat_layout.py -v` |
| Rust | The owning crate's Cargo command; see [AGENTS.md](../AGENTS.md#building-and-testing) |

In fast mode the parity runner puts up to 25 cases of `node-suite/` into one program,
because a program's compile, link and first start cost more than a small case. Each case
still runs in its own process, and one that does not pass runs again in its own program.
A case on which Node itself fails or runs out of time does not run again. That is enough
for a quick round; rarely, a case that would fail alone passes there. It is not for
`language/`: Perry analyses the whole program, so the other cases take a case off the
fast road it was written for, and it still passes. Those folders share programs only
with `--join-all`. Before a merge, run them without it. `--alone` turns sharing off for
every folder; CI always uses it.

The report of a parity run keeps the time and peak memory of each compile and each run.
The run ends with the cases that use clearly more CPU time than Node (`--confirm-slow`
checks all of them); one that costs Perry up to 0.1 s more hides behind Node's start.
`parity.py compare OLD NEW` names what became slower between two reports.

Runners that serve several suites live in [`scripts/`](../scripts/README.md); a
runner of one suite lives beside its inputs here, as in `integration/facts/` and
`integration/wasi/`. Explicit unittest
start directories or qualified module names preserve collection; moving a
module does not automatically enroll it in root-level discovery.

Parity requires the pinned Node oracle, compiler and static runtime archives.
Follow the [building instructions](../AGENTS.md#building-and-testing), not an
unqualified binary or stale archive from another checkout.

## Retained legacy interfaces

`--suite test-files` remains a logical compatibility selector for top-level
entries in `tests/fixtures/programs/`. Their bare case IDs and `test-files`
snapshot subject remain stable; there is no top-level source directory with
that name. Nested resources keep their relative namespaces. New program cases
belong in their parity subject rather than this retained fixture corpus.

`tests/parity/compile-smoke.txt` retains standalone compilation for previously
relocated TypeScript entries. Together with the legacy top-level TypeScript
sources, it also supplies coverage accounting's original TS corpus; the same
legacy TSX files remain included. Fixture exclusion and parity skips must not
silently remove separate compile or PR gates.

Coverage accounting searches source text; it is not runtime behavior proof.
`tests/coverage/audit.sh --markdown` rewrites `tests/coverage/COVERAGE.md`.
`tests/coverage/regen_ts_surface_inventory.py` rewrites five FFI inventories in
`tests/fixtures/programs/`. Run mutating-generator regression checks in an
isolated repository rather than regenerating worktree evidence by accident.

Physical reorganization preserves logical test identities, snapshots, expected
outputs, pins and CI tier policy. It does not manufacture native-only oracles,
fix existing compiler failures or replace specialized upstream harnesses.
See [test structure](../docs/src/testing/test-structure.md).
