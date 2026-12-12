# Testing the web-runtime target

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
  --mode web-runtime --jobs 2 --report "$reports/web-runtime.json"
```

Each case compiles into its own temporary directory. Node runs the generated
`perry-host.js` and its Wasm module. The runner compares normalized, merged
stdout and stderr and the exit status against the usual Node oracle or
explicit expectations. Legacy `--mode web` still uses the HTML host.

The runner reads `tests/parity/snapshots/<platform>-web-runtime/<subject>.json`.
A missing snapshot means no known failures, not a skipped check. Exit 0 means
the selection matches its snapshots, 1 means divergence, and 2 means a harness
error. Keep reports outside the snapshot tree. Do not use `--update` or
`accept` to make an exploratory run green.

## Browser smoke

With an existing `playwright-core` installation visible to Node and its matching
browser binaries available, run:

```sh
node scripts/web_runtime_browser_smoke.cjs          # Chromium
node scripts/web_runtime_browser_smoke.cjs webkit   # optional
```

The smoke compiles a timer program and opens the generated page in a fresh
headless browser context. Requests for the HTML, JavaScript and Wasm are
fulfilled from disk; other requests are blocked. The check requires visible
`start` and `timer` lines and guest exit status 7. A successful smoke exits 0.

For CI, provision the compiler, WASIP1 archive, linker and pinned Node environment
before the parity job. Start with the two cases above; use `--shard N/M` and
distinct report paths when expanding coverage. Preserve each runner's exit
status and archive its report even on failure. Only the separate browser job
needs Playwright and Chromium.
