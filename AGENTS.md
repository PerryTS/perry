# AGENTS.md

Perry compiles TypeScript to native executables: SWC parses, `perry-hir` lowers, `perry-transform` runs IR passes, `perry-codegen` emits LLVM, and the result links against `perry-runtime` and `perry-stdlib`.

This file holds only what the code cannot tell you and what is expensive to get wrong. Design and internals live in `docs/src/` (`docs/src/SUMMARY.md` is the shelf); point-in-time evidence lives in `docs/audits/`.

## Where the change goes

Find the crate that already owns the behavior before writing: the pipeline order is the map, so parsing sits in `perry-parser`/`perry-hir`, IR behavior in `perry-transform`, emitted code in `perry-codegen`, and anything that exists only at runtime in `perry-runtime`/`perry-stdlib`.

- `docs/src/contributing/architecture.md` carries the crate map and the module layout. `docs/src/contributing/crate-policy.md` carries the workspace categories, the dependency rules, and what justifies a crate at all; read it before moving code across a crate boundary or adding a member.
- `perry-runtime` owns values, objects, the heap and the GC; `perry-stdlib` owns the Node and Perry builtin implementations built on them. A builtin that needs the heap belongs in stdlib.

## Every change

- `main` is protected: PRs only, squash or rebase merge. The only required check is `pr-gate`; `scripts/ci_plan.py --table` shows what runs in each tier (`docs/src/testing/ci-tiers.md`).
- `.github/pull_request_template.md` is the contract a PR is reviewed against: one logical change, a summary, a test plan carrying the commands actually run, and the paths a user-visible change touches.
- Do not bump the version in a PR, maintainer-authored ones included. `[workspace.package].version` in `Cargo.toml` is the only copy, and the release maintainer bumps it when cutting a release.
- A change touching `crates/` adds `changelog.d/<PR>-<slug>.md` in the same PR, named for the real PR number. An all-zero `0000-` prefix fails `lint` outright; a wrong real number only warns, because backfills and stacked PRs legitimately name another PR. The `skip-changelog` label covers typo and CI-only churn. Never edit `CHANGELOG.md`; it is frozen.
- A change to the CLI, the stdlib or a runtime API updates `docs/src/` in the same PR; the `check` tier regenerates the API docs and asserts no drift.
- Commits keep the loose `feat:` / `fix:` / `docs:` / `chore:` prefix the log already uses.
- Read `MERGE_GUIDE.md` before landing a queue of PRs.

## Comments

A comment earns its lines only by saying what the code cannot: the invariant, the ordering constraint, the reason the plainer form is wrong. Perry is public and long-lived, so every line a reader pays for must be one a fresh reader needs, not one the author happened to learn.

- `scripts/check_comment_ratio.py` fails a pull request whose added non-blank lines in `crates/*.rs` are too often `//` comments; `MAX_SHARE` and `MIN_LINES` in the script set the limit and the diff size it applies from.

- Write the present tense: the invariant as it holds now. A date, a `used to`, a `previously`, a `for now` describes the commit that wrote it, and the next change makes it false without touching it.
- A PR or issue number may accompany the reason, never replace it. `#6117` alone points into a closed conversation, and it keeps reading as current long after the code moved.
- Delete rather than paraphrase once a comment stops holding. The removed reasoning survives in `git log` and the pull request; the file holds the present.
- Rationale that must outlive a refactor belongs in `docs/src/`, which is reviewed prose. Code keeps the invariant and the pointer to it.
- The comments inside a hunk you edit are yours for that edit: fix or delete the ones that no longer hold instead of leaving them beside a change that contradicts them.

## Building and testing

```bash
scripts/dev_build.sh   # the local round on macOS: the next two lines, skipping what did not change
cargo build --profile perry-dev -p perry -p perry-runtime-static -p perry-stdlib-static
scripts/gc_call_effects/sidecars.sh target/perry-dev   # perry refuses to link without them
cargo test --profile perry-dev -p perry-runtime   # CI runs it with --release
export PERRY_BIN=target/perry-dev/perry   # parity.py defaults to target/release/perry
python3 scripts/parity.py run language typescript --mode fast   # the gap lane of a compiler PR
cargo run --profile perry-dev -- file.ts --trace hir --focus fnName   # one function's HIR
cargo run --profile perry-dev -- file.ts --trace llvm                 # IR in .perry-trace/llvm/
```

- Iterate with `perry-dev`: after a runtime edit it rebuilds the archives in about 25 s and the runtime test binary in about 65 s, where `--release` takes about 95 s and 140 s because it is not incremental and re-runs thin LTO. Programs print the same output. Run the suite once with `--release` before the PR, as CI does, and measure performance with `--release` or `prod`; `perry-dev` builds the runtime at `opt-level = 1`.
- Some rebuilds are wider than the edit, by design: editing `perry-stdlib` or a `perry-ext-*` crate also rebuilds `perry-runtime`, and editing `perry-runtime` also rebuilds `perry-codegen`, `perry-wpfacts` and `perry`, because the realm generator, run by the build scripts of `perry-runtime` and `perry-realm-table` (which `perry-codegen` and `perry-wpfacts` depend on), reads the sources of every crate linked with the runtime. `scripts/dev_build.sh` skips the crates whose inputs kept their content; `CARGO_INCREMENTAL=0` makes each of them a full compile, so never set it yourself: `scripts/dev_build.sh --no-incremental` is for a worktree that builds a tree once. `docs/src/contributing/building.md` has its `test`, `instr`, `clone` and `clean` commands.
- A worktree nested inside another checkout also loads that checkout's `.cargo/config.toml`, and Cargo concatenates arrays across the two: `cargo build-perry` then fails with `unexpected argument 'build' found`, and `rustflags` carries the outer copy too. Pass the alias's `-p` list by hand there.
- `perry-runtime` and `perry-stdlib` are rlib-only. The `.a` archives that `perry compile` links come only from the `*-static` wrapper crates.
- Each test runs in its own process (`panic-abort-tests` in `.cargo/config.toml`), so `perry-runtime` tests run on the default thread count.
- `crates/*/tests/*.rs` suites run on a PR only when the diff names them. Put acceptance coverage in unit tests.
- `./scripts/test_affected_crates.sh --base origin/main` mirrors CI's scope: per-crate Cargo commands from committed, staged and unstaged paths (`--dry-run` prints them). Stage new files first, because untracked paths are ignored. It skips `crates/*/tests/`, and `cargo test --workspace` is not a substitute — per-crate feature sets stay isolated.
- `scripts/asan_runtime_tests.sh [filter]` runs the `perry-runtime` unit tests under AddressSanitizer: about 7 minutes with the build, 70 s without. Use it after a change to native allocations, finalizers or `gc_malloc` objects. It does not see the GC arena.
- `scripts/run_lint_gates.sh` runs every gate the CI `lint` job runs, plus the `warnings` and `check` arms the compile tier derives, in one command. Pick this over the gates that merely look topically relevant to your diff: a gate you did not run is indistinguishable from a gate that passed. `--list` prints the set; `BASE_SHA=origin/main` arms the merge-base comparisons, and `SKIP_COMPILE_GATES=1` says so in its summary while iterating. It needs PyYAML, which only `.github/workflows/test.yml` pins.
- Turnloop is the only event loop. No Tokio dependencies, including optional,
  transitive, target-specific, dev or build dependencies. Run
  `python3 scripts/tokio_inventory.py --offline` before changing dependencies.

## Which layer owns a test

When adding or moving an external suite, use `tests/README.md` for placement and runner entry points. Ask what the assertion needs to see; `docs/src/testing/test-structure.md` has the full layer table. A test in the wrong layer either cannot see its subject or duplicates another layer's work:

- **Beside the code** (`#[cfg(test)]`, `tests.rs` siblings) asserts an invariant of the implementation: an allocation count, a rooting or ordering rule, a release path, private state. This is the layer that can see what a compiled program cannot, and it is where acceptance coverage goes, because a failure here names the mechanism.
- **`crates/*/tests/`** asserts the public API across modules, and `crates/perry/tests/` what the `perry` binary prints: diagnostics, CLI output, determinism. CI selects these from the changed paths (`scripts/ci_test_scope.py`), so a behavior that must never regress silently belongs in a unit test instead.
- **A program case** under `tests/parity/`, at `<root>/<subject>/`, asserts what a compiled program prints or exits with, diffed against Node: `node-suite/<module>`, `language/<area>`, `typescript/<feature>`, `perry/<api>` (with committed expected output) or `npm/<package>`. If the assertion reads as "this program prints X", it belongs here; if it needs to reach inside the runtime, it does not. The folder decides which lanes run a case (`gc/` and `representation/` subfolders enter the GC matrix) and the name decides nothing: name what it checks, with no `test_` prefix or issue number. `tests/fixtures/programs/` takes no new files; `lint` refuses one.

The duplication worth deleting is a Rust test whose only assertion is output a parity case already compares byte for byte, and a parity case built to observe something the runtime must keep internal.

## Program cases

`scripts/parity.py` is the one runner: it compiles each case, runs it, and compares merged stdout+stderr and the exit status with `node --experimental-strip-types`. The oracle is Node `26.12.1`, pinned in `.node-version`; the runner refuses any other, because Node's output is the expected output. Select by subject or path: `python3 scripts/parity.py run node-suite/<module> --mode auto`, with `PERRY_BIN` pointing at the build you just made, or it runs `target/release/perry`. The builtin-module matrix (`node scripts/node_compat_matrix.mjs --module <name>`) uses its own pin, `tools.node.version` — currently **26.12.1**, in `external-tools.json`.

- `--suite test-files` is a logical compatibility selector for `tests/fixtures/programs/`; its bare IDs and `test-files` snapshot subject are retained. New program cases go to their parity subject.
- Each subject has a snapshot in `tests/parity/snapshots/`, at `<platform>-<mode>/<subject>.json`, listing the cases that do not pass. It is checked both ways: a new failure is red, and so is a listed case that starts passing. Re-baseline with `--update`; never hand-edit a status. A crash is never accepted into a snapshot.
- A PR runs only the folders it owns (`scripts/test_owners.py`): `parity-scoped` runs the cases it changes and the subjects its source maps to, and `gap-suite` runs `language/` and `typescript/` when a changed source reaches every program. The sweep and the nightly run the rest, so run a folder yourself when you suspect one the table does not select. Source a Node module gains in a new path needs a row there; the self-test fails on a row that matches nothing.
- Before believing a red gap shard, A/B the named tests against a pristine `main` build.

## Silent failures

These compile and pass locally, then break somewhere else:

- **NaN-boxing:** use `f64::from_bits(u64)`, never `u64 as f64`. Do not box an already-boxed value. Tags are in `crates/perry-abi/src/lib.rs`.
- **Build cache:** a new `PERRY_*` env var read in a compiler-linked crate must go in `COMPILE_ENV_VARS` (or `COMPILE_ENV_EXCLUSIONS` with a reason) in `crates/perry/src/commands/compile/compile_env.rs`, or cached objects serve the old setting.
- **Threads:** a JSValue created on a worker thread is invalid on the main thread. Use `spawn_for_promise_deferred()` and convert on the main thread.
- **Handles:** dispatch has two registries, `HANDLE_METHOD_DISPATCH` and `HANDLE_PROPERTY_DISPATCH`. Register both.
- **GC roots in codegen:** a GC-managed value's root store must dominate every later site that can collect. Violations surface cycles later as `TypeError: value is not a function`. See `docs/src/internals/gc-rooting-invariant.md`.
- **GC roots in the runtime:** a cache holding a raw heap pointer is a root. Register it with `gc_register_mutable_root_scanner` (`crates/perry-runtime/src/gc/roots.rs`) in the same commit. A perfectly reproducible GC bug usually means an unrooted table.

Areas where the symptom is rarely the bug: the async-to-generator transform, native base-class subclassing, and the two prototype paths (`CLASS_PROTOTYPE_OBJECTS` vs `CLASS_DECL_PROTOTYPE_OBJECTS`). For GC bugs, `PERRY_GC_SCHEDULE_SEED=<u64> PERRY_GC_PROTECT_FROMSPACE=1` turns a stale pointer into an immediate fault; every knob is documented in `docs/src/internals/garbage-collector.md`.

## Verifying a runtime change

A clean `git status` says nothing about what you link.

- Rebuild with the `*-static` crates, pin `PERRY_RUNTIME_DIR`, and confirm the `.a` mtime moved after your edit. Otherwise both arms of an A/B link the same stale archive. Keep the package set identical across builds.
- A prebuilt binary in another worktree may come from that worktree's uncommitted changes. Build your own reference and check it first.
- Read the harness's exit code, not that of a wrapper pipe.

## Gates that ratchet

Most structural gates here compare the tree against a committed baseline instead of an absolute bound, so they fail on *growth*: `scripts/raw_handle_debt.py`, `scripts/runtime_size_budget.py`, `scripts/test262_ratchet.py`, and the committed baseline files they compare against.

- A baseline moves **down**. `--update` refuses to raise it, and CI also runs the differential arm (`--no-raise-vs <merge-base>`), so widening a baseline or a per-module ceiling to cover new debt fails the pull request from the other side. Remove the debt site instead.
- `scripts/check_file_size.sh` is the same idea plus an ALLOWLIST, and it measures lines of **code**: comments and blank lines are free, test code still counts. An exemption records its exact count, so it is re-asserted rather than inherited — a stale count fails as loudly as an oversized file, and `--update` re-records every entry and retires the ones that no longer need one. An allowlisted file has no size protection left, so hold it to the cap anyway, and treat adding an entry as the last resort that names the follow-up. Its error text also carries the split recipe: extract a function group into a sibling module and re-export it from `mod.rs` with explicit named `use` statements, since globs do not propagate through transitive re-exports.
- Splitting a module that carries ledgered debt requires the ledger line to travel with it: the moving line takes a trailing `# moved-from: <old path>` so the merge-base arm credits what the source gave up (`scripts/raw_handle_debt.py`, "RELOCATIONS"). Without it, a module whose debt is spread across it cannot be split at all.
- A new test file in a suite with an explicit registry is no test at all until it is registered. `scripts/check_test_registration.py` runs in `lint`; `docs/src/testing/test-registration.md` says which suites glob and which keep a list.

## Four ways a gate can be unable to fail

Check all four when adding or reviewing a gate:

1. **`continue-on-error: true`** on the job.
2. **Not in branch protection's required contexts**: it reports failure without blocking.
3. **Unconditional `cancel-in-progress`**: each merge cancels the previous `main` run. Scope cancellation to `pull_request`.
4. **The gate runs but its subject never did**: assert the subject was live (for example `copied_objects > 0`), not merely that nothing threw.

A new gate has never been green: run it once, then make it required.

## GC knob kill-policy (binding)

Every GC env knob has a required CI arm exercising its OFF state, or it is deleted after one release of soak. At most one diagnostic-only knob may exist at a time, labelled untested. When a knob's off-state stops being exercised, delete the off-state and the code behind it.

## Reading JSON output

- Check the producer's output format. A stream of JSON objects is not
  necessarily JSONL: an object can span lines. Keep stderr separate. For a
  small capture with jq available, use `jq -s` to parse all values, filter
  for the intended job and state, then take the last match. Check for no
  match and a nonzero exit. In Python, advance `JSONDecoder.raw_decode`
  by its returned offset, skipping whitespace between values. Don't
  discard malformed input or stop at the first successful decode.
