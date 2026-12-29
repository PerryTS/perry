# Testing the web target

How to test a change to `--target web`: programs compared with Node, tests in real browsers, and a
speed comparison.

Every part needs the Node version of `.node-version`, `npm ci --ignore-scripts`, and:

| Variable | Value |
|---|---|
| `PERRY_BIN` | The full path of the compiler |
| `PERRY_RUNTIME_DIR` | The directory of `libperry_runtime.a` for **wasm32-wasip1**, not the native one |
| `PATH` | Must have `wasm-ld`; the browser tests also need `wasmtime`, or `WASMTIME` |

[Building from source](../contributing/building.md#the-wasi-and-web-targets) has how to make them.

## Program parity

```sh
reports=$(mktemp -d)
python3 -B scripts/parity.py run \
  language/math/math-args-extra.ts \
  language/math/math-args-missing.ts \
  --mode web --jobs 2 --report "$reports/web.json"
```

Each case is compiled into a temporary directory, and Node runs its `perry-host.js`.
`--mode web-legacy` tests the older target. Exit code 0 means the results are as expected, 1 that
they differ, and 2 that the runner itself failed. No snapshots are kept for this mode, so every case
must pass. Do not use `--update` to make a trial green.

A program may read the repository and `/tmp`. The [rules for files](../platforms/web.md#files) have
tests of their own:

```sh
node --test crates/perry/src/commands/compile/run_pipeline/wasi-fs.test.mjs
```

Some cases cannot pass in a page: it has no UDP and cannot accept connections, so `bind` and
`listen` fail. On arm64, V8 computes `Math.exp` with one more bit than WebAssembly can. If a case
fails, try it natively too: a case that fails in both is not a fault of the web target.

## Browser suite

`tests/web-runtime/*.test.mjs` compiles small programs and documentation examples with
`--target web`, serves each bundle from `127.0.0.1` and drives it in Chromium and WebKit with
`playwright-core`. A program's output is read from devtools (`page.printed()`), not from the page.
It runs under `node --test`, with the environment above and `wasmtime` on `PATH` (or `WASMTIME`).

```sh
npm ci --ignore-scripts
npx playwright-core install chromium webkit
npm run test:web-runtime
node --test --test-name-pattern=webkit tests/web-runtime/styles.test.mjs  # one slice
```

`harness.mjs` holds the compile, serve and browser lifecycle; fixture programs are in `programs/`. A
test fails on any uncaught page error, and the page may fetch nothing but its own bundle.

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

In CI the `web-runtime-browser` job runs the suite against the compiler and archive that
`wasi-execution-p1` builds. It is part of `pr-gate`: when the plan selects it, a failed, cancelled
or skipped run fails the gate, and so does a run in which no test executed.

The `web-doc-examples` job compiles, without a browser, every `docs/examples` file whose
`// targets:` banner lists `web` (`npm run test:web-doc-examples`), with the same compiler and
archive. It is part of `pr-gate` too, and fails when no test in its report ran. An example that
cannot link yet goes in `cannotLink` in `tests/web-doc-examples/web.test.mjs` with its reason; the
test fails when a listed example starts to compile.

## Closed DOM programs

`web_dom_is_closed` in `crates/perry/src/commands/compile/optimized_libs.rs` proves that a
one-module `perry/ui` program can only render values and run its own callbacks. Such a program links
neither the Unicode RegExp tables nor the JSON engine, so a wrong proof is not loud: `JSON.*`
returns `undefined`. The proof admits an explicit set of names and expression kinds and stays open
for everything else. Admit a new one only with a unit test and a browser control showing that it
reaches no parser or pattern compiler.

The allowed names are `WEB_DOM_CONSTRUCTORS` and `WEB_DOM_FUNCTIONS`. Loops, conditions,
comparisons, property reads and any other call, `console.log` included, make the proof fail. So does
a `State` that nothing on the page shows or listens to.

```sh
node --test tests/web-runtime/unicode.test.mjs   # installers and behavior, both browsers
```

## Performance harness

`scripts/bench/web_runtime_perf.cjs` compiles the same UI programs with `--target web-legacy` and
`--target web`, serves them from `127.0.0.1` and measures both in Chromium and WebKit. It needs the
environment above, `python3` and `playwright-core` with both browsers. It reports numbers and has no
thresholds; it is not part of CI.

```sh
node scripts/bench/web_runtime_perf.cjs > "$reports/perf.json"            # 3 runs
node scripts/bench/web_runtime_perf.cjs --runs 10 > "$reports/perf.json"  # less noise
```

The programs are `docs/examples/ui/counter.ts`, generated lists of 10, 100 and 1000 buttons with one
State-bound label, and a Slider whose callback writes State. Each sample uses a fresh browser
context. Every value is the median and p95 across runs; times are milliseconds.

| Key | Meaning |
| --- | --- |
| `firstPaintMs` | navigation to the second frame after the widgets mount |
| `createWidgetsMs` | first button or input created to the tree mounted |
| `clickP50Ms`, `clickP95Ms` | 200 clicks, each from a fresh frame, to the label's DOM write |
| `sliderBacklogMs`, `sliderCallbacks` | 200 `input` events in one task: time to the final value, and State writes seen |
| `wasmMemoryBytes` | linear memory after the interactions |
| `compileStartAtMs`, `compiledAtMs`, `instantiatedAtMs`, `appRunAtMs` | timestamps since navigation, `--target web` only |

`bytes` sums raw, gzip and br over every emitted file, as `scripts/bench/web_runtime_size.py`
defines them. A browser without JSPI fails the run.

