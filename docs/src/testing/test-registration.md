# Test Registration (dark tests)

> **A new test file must be registered in its suite's registry, or it will not
> run.** Most of Perry's suites glob their inputs, but some do not — they read an
> explicit list. A file added to one of those without its registry line is not a
> failing test, it is *no test at all*.

`scripts/check/check_test_registration.py` enforces this. It runs in the `lint` job on
every pull request, takes about a fifth of a second, and needs no compiler, no
Node and no build.

```bash
python3 scripts/check/check_test_registration.py             # the gate
python3 scripts/check/check_test_registration.py --list      # what is in scope, and what is not
python3 scripts/check/check_test_registration.py --self-test # prove the gate can still fail
```

## Why this exists

A dark test is invisible in exactly the way that matters. The PR is green. The
reviewer sees a witness in the diff and a passing CI run next to it and reads
the two together as "covered". Nothing says otherwise, because nothing ran.

It happened four times to the GC witnesses (#7192, #7216, #7252, #7270) while a
corpus file listed them, and the checks that would have caught it sat behind a
full compiler build outside the required contexts. Those witnesses now run by
folder: a case in a `gc/` or `representation/` folder under `tests/parity/` is in
the matrix because it is there. Prefer that for a new suite, and keep a registry
only when each entry carries data a folder cannot.

## Registry-driven suites

Run `--list` for the authoritative version with every exclusion and its reason.

| Registry | Candidate files | Runner |
|----------|-----------------|--------|
| `tests/features/feature_matrix.toml` | `tests/features/probes/**/*.ts` | `scripts/generate/gen_feature_matrix.py` (`feature-matrix`) |
| `benchmarks/gates/compiler_output/workloads.toml` | `benchmarks/gates/compiler_output/fixtures/**/*.ts` | `scripts/test/compiler_output_regression.py` (`compiler-output-regression`) |
| a `mod` declaration in the parent module | `crates/*/**/tests/**/*.rs` below a suite root | `cargo test` |

The last one is the Rust analogue and it is worth spelling out: cargo
auto-discovers `crates/<crate>/tests/<suite>.rs`, but a file one level deeper —
a suite's module directory, or a `#[cfg(test)]` submodule under `src/` — only
compiles if a `mod` declaration names it. Without one, rustc never parses the
file. It is not dead code; it is not code. No warning fires.

Everything else is glob-driven and cannot go dark. `--list` names those too, so
"considered and safe" is distinguishable from "never looked at".

## What the gate does, and what it refuses to do

Per CLAUDE.md's *four ways a gate can be unable to fail*:

- **It cannot pass vacuously.** Every mechanism declares a floor on its
  candidate set and fails if the glob stops matching. "0 dark files over 0
  candidates" and "0 dark files over 157 candidates" print the same verdict and
  mean opposite things, so the summary always names the counts:
  `checked N files against M registries`.
- **It is proven able to fail.** `--self-test` plants an unregistered file into
  each mechanism — over the real registries, via an in-memory
  overlay, so nothing touches your working tree — asserts the gate names it,
  then removes it and asserts the gate goes green again. It also asserts a
  collapsed candidate set fails, a stale exclusion fails, and a registry entry
  whose file is gone fails.
- **Exclusions are named, not counted.** A numeric threshold cannot tell a new
  dark file from an old one: fix one, add one, and the tally is unchanged. Every
  non-registered candidate is listed in the script with a reason. A stale
  exclusion — one that matches no file on disk — is itself a failure, so an
  excuse cannot outlive the file it excuses.
- **It runs where it blocks.** It is a step in `lint`, which is already a
  required context. That placement is deliberate: forgetting to add a new job to
  branch protection is hazard 2, and `gc-root-dominance` sat red and blocking
  nothing for days because of it. This gate adds no new job, so there is no
  branch-protection step left to forget.

## When it fires

You will see something like:

```
TEST REGISTRATION: a test file exists that nothing runs.

  - DARK TEST tests/features/probes/closures/new-probe.ts
      exists on disk but is not registered in tests/features/feature_matrix.toml, so
      scripts/generate/gen_feature_matrix.py (feature-matrix.yml) never runs it.
      Register it there, or add it to this script's `feature-matrix-probes`
      exclusions with a reason.
```

Two ways out, and only two:

1. **Register it.** Add the line to the named registry. This is almost always
   the right answer — you wrote the file to run.
2. **Exclude it, with a reason.** If the file is genuinely a helper (a fixture
   imported by a registered test, a vendored dependency, a workload driven by a
   *different* registry), add it to that mechanism's `exclusions` dict in
   `scripts/check/check_test_registration.py` and say why in prose. Reviewers read
   that text; "excluded" on its own is not an answer.

There is deliberately no third way. No threshold to bump, no `--allow-dark`, no
environment variable.

## GC witness execution metadata

Registration is not proof that a witness ran under its required conditions.
Use `// parity-env: KEY=VALUE ...` for explicit stress settings. The matrix
validates its GC-only settings and applies them at compile time and runtime
only in `loop_polls`; shipped/default/OFF controls remain unchanged.
`// parity-node-argv: --expose-gc` reaches the Node oracle in both harnesses.

`// parity-rlimit-as-mb: 2048` requires a 2048 MiB **process address-space**
ceiling, not an RSS limit or GC pressure target. Both harnesses validate this
positive integer and apply it only to the native witness run (only `loop_polls`
in the matrix), never to Node or compilation. Setup/readback failure refuses
execution with exit 125. Hosts that cannot enforce `RLIMIT_AS` need native
acceptance on a supported host; an uncapped run is not a substitute.

## Not covered

Standalone scripts under `tests/integration/` and `tests/tooling/` have no registry
to diff against: each needs a caller in a workflow or a harness.
`scripts/test/run_compiler_scripts.sh` runs all of `tests/integration/compiler/`, so a
script placed there needs no further wiring.
