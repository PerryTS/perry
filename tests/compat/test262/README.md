# Test262 subset comparison (#799)

Runs the subset of ECMAScript [Test262](https://github.com/tc39/test262)
that's applicable to Perry's TS subset, in both Perry and Node, and
buckets the diff by category.

Companion to the Node-core radar (`../node-core/`, #800): that one pulls
Node's own `test/parallel` corpus to probe the `node:*` **APIs**; this one
pulls TC39's Test262 to probe the **language**. The node-core radar
does not block merges; this subset is ratcheted nightly (see below).

## What runs

`features-applicable.txt` enumerates the Test262 feature tags whose tests
Perry can reasonably be expected to handle. The runner walks
`test/language` and `test/built-ins` (override with `--dir`) and includes
a case unless:

- it declares a `features:` tag that isn't on the applicable list (e.g.
  `Temporal`, `regexp-lookbehind`); or
- it carries a flag we can't honour as a plain script — `module` (needs
  ESM loader semantics), `CanBlockIsFalse`/`CanBlockIsTrue` (needs a
  multi-realm host); or
- it leans on a `$262` host intrinsic (`detachArrayBuffer`,
  `createRealm`, `evalScript`, the agent API) that neither bare runtime
  provides — those would throw under *both*, a false agreement; or
- it lives under an out-of-scope subtree (`intl402`, `staging`, `eval`,
  `Atomics`, `SharedArrayBuffer`, `Temporal`, `RegExp/lookbehind`).

Pass `--all-features` to ignore the feature allow-list and run every
discovered case (useful for measuring the raw denominator).

`staging` (TC39 proposals) is the one subtree skipped wholesale by default,
but naming it explicitly bypasses that guard so you can measure it on demand
(#5299): `scripts/test/test262_subset.py --dir staging`. Any subtree the user
names with `--dir` is honoured even if it would otherwise be path-skipped.

### Self-validating features (oracle can't run them) — #4792

Some features Perry implements aren't in the Node oracle at all — `Temporal`
is the motivating case (Node v22/v25 ship no `Temporal` global). A plain
differential would score every Perry success as a `runtime-fail` (Node throws
`Temporal is not defined`, Perry runs clean), so those ~4,600 tests were
excluded outright and the work went unmeasured.

`self-validate-features.txt` lists the feature tags to score this way. A case
carrying one of them:

- is discovered even though the tag is (by definition) absent from
  `features-applicable.txt` — it bypasses that gate and counts toward the
  denominator;
- is judged **Perry-only**, dropping the Node oracle. Test262 cases are
  self-checking (`assert.*` throws on failure), so a positive case **passes**
  iff its Perry binary runs to completion without throwing (exit 0); a negative
  case passes iff it threw (exit != 0). These land in the normal
  `pass`/`runtime-fail`/`compile-fail` buckets, so `built-ins/Temporal` shows
  up as its own per-dir cluster.

The report's `self_validated` block records `{features, judged, pass,
pass_pct}`, and the console prints a `self-validated N/M = X%` line, so the
Perry-only measure stays legible alongside the differential parity number.
Remove a tag from the file once the oracle Node build ships the feature.

## How it works

Test262 cases are silent on success and `throw` on failure, so the
primary signal is **exit-code parity**, with stdout as a secondary
tiebreak for clean runs.

Each case needs a harness host that defines `Test262Error`, `assert`,
etc. The runner assembles each case the way TC39's own runner does —
concatenating the default harness (`sta.js` + `assert.js`), a tiny host
`preamble.js` (`print` / `$DONOTEVALUATE`), any `includes:` files, and
the test source into one script — then runs that **single script** under
both runtimes. `onlyStrict` cases get a `"use strict";` prologue;
`async` cases pull in `doneprintHandle.js`; `raw` cases run verbatim with
no harness. Because both runtimes load the *same* assembled script, the
differential compares the two runtimes' **builtins**, never their
harnesses.

The Node oracle runs the assembled script through `host-run.cjs`
(`vm.runInThisContext`) rather than `node case.js` directly. `node file.js`
evaluates a file as a **CommonJS module**, scoping its top-level
`var`/`function` declarations to the module wrapper instead of the global
object — which diverges from both a conforming Test262 host and Perry, and
breaks any case whose harness intrinsics must be reachable from global
scope (notably the Annex B `eval-code/indirect` family, where an indirect
`(0,eval)(...)` runs in global scope and otherwise can't see a
module-scoped `assert`). `runInThisContext` restores true global-script
semantics so the oracle agrees with a conforming host (#5346).

Raw CommonJS/JS runs under Perry because Perry feeds user `.js` through
the native AOT pipeline (the same path `compilePackages` uses; see #668).

### Buckets

Test262 is full of **negative tests** where the *correct* behaviour is to
reject (a SyntaxError at parse, or a thrown error at runtime). So — unlike
the Node-core radar, which drops every case Node fails (`node-skip`) — this
runner buckets by Perry-vs-Node **agreement**:

- `pass`         — Perry agrees with Node: both ran clean (exit 0) with
                   matching stdout (positive case), **or** both rejected
                   (negative case — Node exits non-zero and Perry rejects
                   at compile *or* runtime).
- `diff`         — both ran clean (exit 0) but stdout differs.
- `runtime-fail` — verdict mismatch on a case Perry *compiled*: Node ran
                   clean but Perry threw, or Node rejected but Perry ran
                   clean (a missed negative).
- `compile-fail` — Perry refused to compile a case Node ran clean. (When
                   Node *also* rejected, Perry's compile rejection is the
                   correct answer and lands in `pass`.)
- `skip`         — couldn't assemble (missing include), needs an
                   unsupported flag / `$262` host API, or *compiled but then*
                   hit a construct the AOT model categorically can't evaluate
                   at runtime — a runtime-string `eval()` / `new Function()`,
                   a runtime-computed dynamic `import()`, or a `.wasm` import
                   (Perry throws `… cannot run in an ahead-of-time compiled
                   binary`; see the AOT-eval note below, #5593). Excluded from
                   the parity verdict — never charged against Perry.

`parity_pct = pass / (pass + diff + runtime-fail + compile-fail)`. The
report also records `negative_agreements` (how many of the passes are
both-runtimes-correctly-rejected) so the language-correctness signal and
the negative-rejection signal stay legible.

### Runtime-string `eval` / `new Function` — a permanent AOT limitation (#5593)

Perry compiles ahead-of-time: there is no interpreter in the produced binary,
so a `eval()` / `new Function()` whose **source is only known at runtime**
cannot be evaluated. `PERRY_ALLOW_EVAL=1` (set in the compile env above) makes
Perry const-fold the cases whose argument is a *constant string* — those run —
but the rest are compiled to a deferred site that throws
`eval() cannot run in an ahead-of-time compiled binary (file:line)` if it is
ever reached. The same deferral covers `new Function(body)`, a runtime-computed
dynamic `import()`, and a `.wasm` import.

In Test262 this hits a cluster of Annex B cases — `annexB/language/eval-code/
direct/*` (B.3.3 sloppy block-function hoisting, *probed* via a runtime `eval`)
and a few `annexB/built-ins/RegExp/*` — roughly 72 cases as of the 2026-06-23
sweep. These are **out of scope by construction**, not a language-parity gap:
they require an interpreter Perry deliberately doesn't ship. The runner detects
the sentinel error in the compiled binary's output and buckets such a case as
`skip` (excluded from the parity verdict) instead of charging it as a
`runtime-fail`. This is a deliberate **WONTFIX**: closing it would mean
embedding a runtime JS interpreter, which is a non-goal for an AOT compiler.

## Files

- `features-applicable.txt` — curated allow-list of feature tags.
- `self-validate-features.txt` — feature tags scored Perry-only because the
  Node oracle can't run them (e.g. `Temporal`); see #4792.
- `pinned-sha.txt` — the Test262 SHA the corpus is pulled from.
- `preamble.js` — host shims (`print`, `$DONOTEVALUATE`) prepended to
  every non-`raw` assembled case under both runtimes.
- `host-run.cjs` — Node oracle entry point; runs an assembled case as a
  global script via `vm.runInThisContext` (see the harness note above, #5346).
- `report.json` — written by the runner (a generated artifact; not
  committed).

## How to run locally

For the focused c262 parity slice used by the language/expressions parity
work, run the wrapper:

```bash
scripts/test/test262_focused_report.py
```

The wrapper vendors `vendor/test262` at `pinned-sha.txt` if it is missing,
builds Perry when `target/release/perry` is missing with:

```bash
cargo build --release -p perry -p perry-runtime -p perry-stdlib
```

Then it runs:

```bash
scripts/test/test262_subset.py --root vendor/test262 --dir language/expressions --max 500 --sample-cap 1000000
```

Reports are written under the ignored `tests/compat/test262/reports/`
directory:

- `focused-language-expressions-500.json`
- `focused-language-expressions-500-problems.tsv`

The TSV is generated by parsing the JSON report's `samples` object and emits
`bucket`, `test`, and `reason` rows for `diff`, `runtime-fail`, and
`compile-fail`. For a quick end-to-end smoke run, pass a smaller cap, e.g.
`scripts/test/test262_focused_report.py --max 5`.

```bash
# 1. Vendor Test262 at the pinned SHA (large; not committed).
git clone --depth 1 https://github.com/tc39/test262 vendor/test262
(cd vendor/test262 && git fetch --depth 1 origin "$(cat ../../tests/compat/test262/pinned-sha.txt)" \
   && git checkout FETCH_HEAD)   # optional: pin exactly

# 2. Build Perry.
cargo build --release -p perry -p perry-runtime -p perry-stdlib

# 3. Run the subset.
scripts/test/test262_subset.py --root vendor/test262                       # full default scope
scripts/test/test262_subset.py --root vendor/test262 --dir language/expressions
scripts/test/test262_subset.py --root vendor/test262 --max 500             # cap for a quick read
```

## Full corpus and the nightly CI ratchet

`--full-corpus` measures the figure other engines publish: every case under
`test/` (including `intl402`, `staging` and `annexB`), with no feature
allow-list, judged by Perry alone. A positive case passes when it exits 0 (and,
for `async` cases, prints `Test262:AsyncTestComplete`); a negative case passes
when Perry rejects it at compile time or it throws. `module` cases compile as
ES modules (the harness's top-level bindings are published on `globalThis`, as
a host's global harness script would be), and a minimal `$262` shim provides
`global`, `gc` and `detachArrayBuffer`. Cases that still cannot run here
(`CanBlock*` flags, the `agent` / `createRealm` / `evalScript` / `IsHTMLDDA`
host hooks, runtime-string `eval`) are `skip` and count as failed. The error
type of a negative case is not checked.

The full-tier `test262` job runs it in 16 shards at `pinned-sha.txt`.
`test262-aggregate` merges the shard reports with `scripts/test/test262_ratchet.py`,
writes the pass rate over the whole corpus to the run summary, and compares it
with `baseline.json`:

- a failing test missing from `known_failures` is a regression;
- a `known_failures` entry that now passes is stale: delete it in the fix;
- `pass` below `min_pass` fails, which also catches a lost shard or a case
  that moved from pass to skip.

To re-baseline (a new pinned SHA or Node version, or a batch of fixes), download
the shard artifacts and run:

```bash
scripts/test/test262_ratchet.py --update test262-shard-*/test262-shard.json
```

Part of #793. Companion job to #800 (Node's own test corpus).
