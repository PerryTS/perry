# AGENTS.md

Perry compiles TypeScript to native executables: SWC parses, `perry-hir` lowers, `perry-transform` runs IR passes, `perry-codegen` emits LLVM, and the result links against `perry-runtime` and `perry-stdlib`.

This file holds only what the code cannot tell you and what is expensive to get wrong. Everything else is in `docs/src/` (`docs/src/SUMMARY.md` is the list): `contributing/architecture.md` for where code lives, `contributing/building.md` for builds, `testing/test-structure.md` for tests, `internals/` for design.

## Every change

- Put it in the crate that already owns the behavior. `perry-runtime` owns values, objects, the heap and the GC; `perry-stdlib` owns the Node and Perry builtins on top of them. Read `docs/src/contributing/crate-policy.md` before you move code between crates or add one.
- `main` takes pull requests only, squash or rebase. The only required check is `pr-gate` (`docs/src/testing/ci-tiers.md`).
- `.github/pull_request_template.md` is what a PR is reviewed against: one logical change, a summary, and the commands you actually ran. Measurements and other evidence of one moment go there, not in the docs.
- Never bump the version: `[workspace.package].version` in `Cargo.toml` is the only copy, and whoever cuts a release changes it. Never edit `CHANGELOG.md`; it is frozen.
- A change in `crates/` adds `changelog.d/<PR>-<slug>.md` in the same PR, with the real PR number. `0000-` fails `lint`. The label `skip-changelog` is for typos and CI only.
- A change to the CLI, the stdlib or a runtime API updates `docs/src/` in the same PR. `scripts/regen_api_docs.sh` writes the API reference; never edit it by hand.
- Turnloop is the only event loop. Tokio is refused as any kind of dependency, transitive and dev ones included: run `python3 scripts/check/tokio_inventory.py --offline` before you change dependencies.
- Commit messages start with `feat:`, `fix:`, `docs:` or `chore:`. Read `docs/src/contributing/merging.md` before you land several PRs.

## Comments

A comment earns its lines only by saying what the code cannot: the invariant, the ordering constraint, the reason the plainer form is wrong.

- `lint` fails a PR that adds too many `//` lines in `crates/*.rs` (`scripts/check/check_comment_ratio.py`).
- Write what holds now. A date, `used to`, `previously` or `for now` describes a commit, and the next change makes it false.
- An issue number may accompany the reason, never replace it.
- Delete a comment that stops holding, also one that you find inside a hunk you edit. `git log` keeps the old reason.
- A reason that must outlive a refactor belongs in `docs/src/`; the code keeps the invariant and a pointer.

## Building and testing

```bash
scripts/dev_build.sh   # the next two lines, skipping what did not change; deletes old variants first
cargo build -p perry -p perry-runtime-static -p perry-stdlib-static
scripts/gc_call_effects/sidecars.sh target/perry-dev   # perry refuses to link without them
./scripts/test_affected_crates.sh --base origin/main   # stage new files first
export PERRY_BIN=target/perry-dev/perry                # parity.py defaults to target/release/perry
python3 scripts/parity.py run language typescript --mode fast   # for a compiler change
BASE_SHA=origin/main scripts/run_lint_gates.sh         # every lint gate of CI; needs PyYAML
cargo run -- file.ts --trace hir --focus fnName        # one function's HIR; `--trace llvm` writes .perry-trace/llvm/
```

- A cargo command without a profile uses `perry-dev`, without debug assertions. Run the suite once with `--release` before the PR, as CI does, and measure speed only with `--release` or `prod`.
- Only the `*-static` crates write the `.a` archives that `perry compile` links.
- `cargo test --workspace` is no substitute for the affected-crates script: features must stay separate per crate.
- Run all lint gates, not the ones that look related. A gate you did not run looks exactly like one that passed.
- Never set `CARGO_INCREMENTAL` or `RUSTFLAGS`: the first makes every build a full one, the second drops the unwind tables that exceptions need.
- A worktree inside another checkout also loads that checkout's `.cargo/config.toml`, and arrays of both are joined. `cargo build-perry` then fails with `unexpected argument 'build' found`: pass its `-p` list by hand.
- After a change to native allocations, finalizers or `gc_malloc` objects, run `scripts/test/asan_runtime_tests.sh [filter]`. It does not see the GC arena.

## Tests

- **A rule of the implementation** (rooting, order, allocation, private state) is a unit test beside the code. Acceptance coverage goes here: suites in `crates/*/tests/` run on a PR only when the diff names them.
- **What a program prints or exits with** is a case under `tests/parity/`, at `<root>/<subject>/`. The folder decides which lanes run it. Name it for what it checks, with no `test_` prefix or issue number. `tests/fixtures/programs/` takes no new files.
- Do not write a Rust test whose only assertion is output that a parity case compares, nor a parity case that tries to see inside the runtime.
- The oracle is Node `26.12.1`, pinned in `.node-version`; the runner refuses any other. The builtin-module matrix has its own pin, `tools.node.version` — currently **26.12.1**, in `external-tools.json`.
- Snapshots in `tests/parity/snapshots/` list the cases that do not pass, and a listed case that starts passing is red too. Re-baseline with `--update`; never edit a status by hand, and never accept a crash.
- A PR runs only the folders that `scripts/ci/test_owners.py` maps to its source. Run a folder yourself when you suspect one that it does not select, and add a row for source in a new path.
- Some suites read a list of files. A new file that is not on it never runs: `python3 scripts/check/check_test_registration.py`.
- Before you believe a red gap shard, run the same cases on a clean build of `main`.

## Silent failures

These compile and pass locally, then break somewhere else:

- **NaN-boxing:** use `f64::from_bits(u64)`, never `u64 as f64`. Do not box an already-boxed value. Tags are in `crates/perry-abi/src/lib.rs`.
- **Build cache:** a new `PERRY_*` env var read in a compiler-linked crate must go in `COMPILE_ENV_VARS` (or `COMPILE_ENV_EXCLUSIONS` with a reason) in `crates/perry/src/commands/compile/compile_env.rs`, or cached objects serve the old setting.
- **Threads:** a JSValue created on a worker thread is invalid on the main thread. Use `spawn_for_promise_deferred()` and convert on the main thread.
- **Handles:** dispatch has two registries, `HANDLE_METHOD_DISPATCH` and `HANDLE_PROPERTY_DISPATCH`. Register both.
- **GC roots in codegen:** on shadow-frame targets (wasm and others) a GC-managed value's root store must dominate every later site that can collect; native targets are scanned. Violations surface cycles later as `TypeError: value is not a function`. See `docs/src/internals/gc-rooting-invariant.md`.
- **GC roots in the runtime:** a cache holding a raw heap pointer is a root. Register it with `gc_register_mutable_root_scanner` (`crates/perry-runtime/src/gc/roots.rs`) in the same commit. A perfectly reproducible GC bug usually means an unrooted table.

The symptom is rarely the bug in the async-to-generator transform, native base-class subclassing, and the two prototype paths (`CLASS_PROTOTYPE_OBJECTS` vs `CLASS_DECL_PROTOTYPE_OBJECTS`). For GC bugs, `PHEAP_POISON=1` makes the use of a freed cell fail at once and `PHEAP_VERIFY=1` checks the heap at each collection; `docs/src/internals/gc-rooting-checks.md` has every knob.

## Verifying a runtime change

A clean `git status` says nothing about what you link.

- Rebuild the `*-static` crates, pin `PERRY_RUNTIME_DIR`, and confirm that the time of the `.a` moved. Otherwise both arms of an A/B link the same stale archive. Keep the package set identical across builds.
- A binary in another worktree may come from uncommitted changes. Build your own reference.
- Read the harness's exit code, not that of a wrapper pipe.

## Gates that ratchet

Most structural gates compare the tree with a committed baseline, so they fail on growth.

- A baseline moves **down**. `--update` refuses to raise it, and CI compares with the merge base too, so a wider baseline or ceiling fails. Remove the debt instead.
- `scripts/check/check_file_size.sh` counts lines of code, tests included and comments not. Its error text says how to split a file. An entry in its ALLOWLIST is the last resort and names the follow-up.
- When you split a module that has ledgered debt, move its ledger line too, with a trailing `# moved-from: <old path>` (`scripts/check/raw_handle_debt.py`, "RELOCATIONS").

## Four ways a gate can be unable to fail

Check all four when adding or reviewing a gate:

1. **`continue-on-error: true`** on the job.
2. **Not in branch protection's required contexts**: it reports failure without blocking.
3. **Unconditional `cancel-in-progress`**: each merge cancels the previous `main` run. Scope cancellation to `pull_request`.
4. **The gate runs but its subject never did**: assert the subject was live (for example `copied_objects > 0`), not merely that nothing threw.

A new gate has never been green: run it once, then make it required.

## GC knob kill-policy (binding)

Every GC env knob has a required CI arm exercising its OFF state, or it is deleted after one release of soak. At most one diagnostic-only knob may exist at a time, labelled untested. When a knob's off-state stops being exercised, delete the off-state and the code behind it.

The same rule holds outside the collector: an off switch goes after one release if no CI job tests it off.
