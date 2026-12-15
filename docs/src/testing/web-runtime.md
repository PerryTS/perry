# Testing the web target

Use the Node version in `.node-version` and the repository's locked npm
dependencies. Set `PERRY_BIN` to the absolute path of the compiler and
`PERRY_RUNTIME_DIR` to the directory containing the **wasm32-wasip1**
`libperry_runtime.a`, not a native archive. Put `wasm-ld` on `PATH`.

## Program parity

```sh
reports=$(mktemp -d)
python3 -B scripts/parity.py run \
  language/math/test_gap_math_args_extra.ts \
  language/math/test_gap_math_args_missing.ts \
  --mode web --jobs 2 --report "$reports/web.json"
```

Each case compiles into its own temporary directory. Node runs the generated
`perry-host.js` and its Wasm module. The runner compares normalized, merged
stdout and stderr and the exit status against the usual Node oracle or
explicit expectations. `--mode web-legacy` uses the previous HTML host.

The runner grants each program the repository and `/tmp` through
`PERRY_WEB_PREOPEN` (see [the filesystem rules](../platforms/wasm.md#filesystem-on---target-web)),
so fixtures and temporary files are real. The host's confinement rules have their
own tests, which also run as a `perry` unit test:

```sh
node --test crates/perry/src/commands/compile/run_pipeline/wasi-fs.test.mjs
```

The runner reads `tests/parity/snapshots/<platform>-web/<subject>.json`.
A missing snapshot means no known failures, not a skipped check. Exit 0 means
the selection matches its snapshots, 1 means divergence, and 2 means a harness
error. Keep reports outside the snapshot tree. Do not use `--update` or
`accept` to make an exploratory run green.

### Accepted differences from `--mode web-legacy`

These cases pass on the legacy `--target web-legacy` backend and not on `--target web`.

| Case | Reason |
| --- | --- |
| `node-suite/fetch/test_gap_turnloop_fetch_pool_wait` | A page cannot accept connections, so `listen` fails. The same holds for any case that starts a server. |
| `node-suite/dgram/api/receiver-validation` | A page has no UDP sockets: `bind` fails with `EADDRNOTAVAIL`, the code `listen` reports there, so a case that binds ends with that error. The missing receiver check is also missing in native builds. |
| `language/math/test_gap_math_exp_node_exact` | arm64 hosts only; see the `Math.exp` note in [the platform page](../platforms/wasm.md). |
| `language/function/test_issue_5908_function_ctor_inherits_proto` | Built-ins are read-only in a compiled program; a native build fails the same way. |
| `language/class/test_issue_3558_computed_accessors`, `language/class/test_gap_element_region_capacity_bound`, `node-suite/domain/domain-constructor-requires-new`, `node-suite/globals/builtin-namespace-descriptors` | A native build prints the same wrong output, so the defect is not web-runtime's. |
| `perry/native/test_precompile_basic` | `precompile` builds a native helper at compile time, and the runner's `PERRY_RUNTIME_DIR` holds only the Wasm archive. With a native archive available the output matches. |

## Browser suite

`tests/web-runtime/*.test.mjs` compiles small programs and documentation examples
with `--target web`, serves each bundle from `127.0.0.1` and drives it in
Chromium and WebKit with `playwright-core`. A program's output is read from
devtools (`page.printed()`), not from the page. It runs under `node --test`, with the
environment above and `wasmtime` on `PATH` (or `WASMTIME`).

```sh
npm ci --ignore-scripts
npx playwright-core install chromium webkit
npm run test:web-runtime
node --test --test-name-pattern=webkit tests/web-runtime/styles.test.mjs  # one slice
```

`harness.mjs` holds the compile, serve and browser lifecycle; fixture programs
are in `programs/`. A test fails on any uncaught page error, and the page may
fetch nothing but its own bundle.

| File | What it covers |
| --- | --- |
| `bundle.test.mjs` | emitted files, the `--brotli` copies, recompile, Node and Wasmtime hosts, event loop handoff, timers and exit status |
| `run.test.mjs` | `perry run web`: the served page in a browser, the server's methods, types and path rules, interrupt and cleanup |
| `dom-seam.test.mjs` | the DOM imports with a hand-written guest; needs no compiler |
| `page.test.mjs` | what the page provides: `fetch`, time zone and locale, devtools output, `localStorage`, `perry/system` |
| `counter.test.mjs`, `layout.test.mjs`, `styles.test.mjs` | guest callbacks, stacks and spacers, computed styles of documented examples |
| `controls.test.mjs`, `textfield.test.mjs`, `visibility.test.mjs` | event order, bursts, detach, bindings and disposal |
| `ffi.test.mjs` | `declare function` imports from the page's `__ffiImports` and the values that cross |
| `unicode.test.mjs` | which engines the link installs, and that those programs behave |
| `runtime-collections.test.mjs` | methods and iterators of `Map`s and `Set`s the runtime builds |

In CI the `web-runtime-browser` job runs the suite against the compiler and
archive that `wasi-execution-p1` builds. It is part of `pr-gate`: when the plan
selects it, a failed, cancelled or skipped run fails the gate, and so does a run
in which no test executed.

The `web-doc-examples` job compiles, without a browser, every `docs/examples`
file whose `// targets:` banner lists `web` (`npm run test:web-doc-examples`),
with the same compiler and archive. It is part of `pr-gate` too, and fails when
no test in its report ran. An example that cannot link yet goes in `cannotLink` in
`tests/web-doc-examples/web.test.mjs` with its reason; the test fails when a
listed example starts to compile.

For program parity in CI, provision the compiler, WASIP1 archive, linker and
pinned Node environment before the job. Start with the two cases above; use
`--shard N/M` and distinct report paths when expanding coverage. Preserve each
runner's exit status and archive its report even on failure.

## Closed DOM programs

`web_dom_is_closed` in `crates/perry/src/commands/compile/optimized_libs.rs`
proves that a one-module `perry/ui` program can only render values and run its
own callbacks. Such a program links neither the Unicode RegExp tables nor the
JSON engine, so a wrong proof is not loud: `JSON.*` returns `undefined`. The
proof admits an explicit set of names and expression kinds and stays open for
everything else. Admit a new one only with a unit test and a browser control
showing that it reaches no parser or pattern compiler.

The admitted names are `WEB_DOM_CONSTRUCTORS` and `WEB_DOM_FUNCTIONS`: the
widgets, state bindings and setters the DOM adapter provides. The admitted
expressions are literals, locals, arrays, `+`, `-`, template interpolation,
object literals, synchronous closures and State reads and writes. Loops,
conditionals, comparisons, property and index reads and any other call, among
them `console.log`, keep the program open. So does a `State` that no binding,
`stateOnChange` or reactive `Text` consumes: the compiler rewrites it to a
string-keyed registry the proof does not cover.

```sh
node --test tests/web-runtime/unicode.test.mjs   # installers and behavior, both browsers
```

## Performance harness

`scripts/web_runtime_perf.cjs` compiles the same UI programs with `--target web-legacy`
and `--target web`, serves them from `127.0.0.1` and measures both in
Chromium and WebKit. It needs the environment above, `python3` and
`playwright-core` with both browsers. It reports numbers and has no thresholds;
it is not part of CI.

```sh
node scripts/web_runtime_perf.cjs > "$reports/perf.json"            # 3 runs
node scripts/web_runtime_perf.cjs --runs 10 > "$reports/perf.json"  # less noise
```

The programs are `docs/examples/ui/counter.ts`, generated lists of 10, 100 and
1000 buttons with one State-bound label, and a Slider whose callback writes
State. Each sample uses a fresh browser context. Every value is the median and
p95 across runs; times are milliseconds.

| Key | Meaning |
| --- | --- |
| `firstPaintMs` | navigation to the second frame after the widgets mount |
| `createWidgetsMs` | first button or input created to the tree mounted |
| `clickP50Ms`, `clickP95Ms` | 200 clicks, each from a fresh frame, to the label's DOM write |
| `sliderBacklogMs`, `sliderCallbacks` | 200 `input` events in one task: time to the final value, and State writes seen |
| `wasmMemoryBytes` | linear memory after the interactions |
| `compileStartAtMs`, `compiledAtMs`, `instantiatedAtMs`, `appRunAtMs` | timestamps since navigation, `--target web` only |

`bytes` sums raw, gzip and br over every emitted file, as
`scripts/web_runtime_size.py` defines them. A browser without JSPI fails the run.

