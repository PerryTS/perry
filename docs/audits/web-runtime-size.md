# Web-runtime size audit — 32a38ab8b662

**Keep the metadata.** Removing seven Perry custom sections saved only 73–96
gzip bytes per page. Code alone accounts for over 6.1 MB raw in every fixture.
No compiler or release setting changed.

## Reproduce

Use absolute paths for `PERRY_BIN`, `PERRY_RUNTIME_DIR` (contains the WASIp1
`libperry_runtime.a`) and `WASMTIME`. Put Node 26.12.1 and wasm-ld 22.1.8 on
PATH. This run used Wasmtime 48.0.0, Python 3.15.3 and zlib 1.2.12.

```sh
scratch=$(mktemp -d)
python3 -B scripts/web_runtime_size.py --out "$scratch/run" > "$scratch/report.json"
python3 -B scripts/web_runtime_size.py --inspect "$scratch/run/empty/baseline/app.wasm"
python3 -B tests/tooling/infrastructure/test_web_runtime_size.py
```

The CLI creates a new directory, compiles each `app.ts` serially with
`compile app.ts --target web-runtime --no-cache -o baseline`,
`PERRY_NO_AUTO_OPTIMIZE=1` and `PERRY_EXTRA_LINK_ARGS=-Map=link.map`.
The JSON includes SHA-256 for each input and asset, section lengths including
framing, and per-engine results. The integration test skips without all three
environment variables. The inspection test needs only Python and Node.

Compiler SHA-256: `9775eb225887e7f418a4bddbcb1e7bc6714666d31893fb1e982b031142841895`

Archive SHA-256: `8fdc7aabc2bd08576b45621f87549226c158d871f581062c277e4338e10b12f2`

## Measured bytes

Each row measures the module alone. Add **7,098 / 2,429 / 2,292** for
`perry-host.js` and **251 / 194 / 137** for HTML (raw / gzip-9 with mtime 0 /
Brotli quality 6). Page gzip sums the three independently compressed bodies.

| Fixture | Raw | Code | Data | Gzip | Brotli | Page gzip | Trim savings raw / gzip / br |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Zero bytes | 6,872,934 | 6,233,884 | 614,463 | 2,327,778 | 1,839,239 | 2,330,401 | 390 / 73 / 66 |
| Console | 6,733,530 | 6,146,039 | 563,964 | 2,282,780 | 1,803,465 | 2,285,403 | 390 / 89 / 80 |
| node:path | 6,740,462 | 6,152,384 | 564,425 | 2,285,304 | 1,805,244 | 2,287,927 | 390 / 96 / 75 |
| Promise + timer | 6,746,016 | 6,156,770 | 565,528 | 2,286,975 | 1,806,305 | 2,289,598 | 390 / 88 / 66 |

The trimmed copy omits only `perry_{atoms,layouts,program,strings,realm,literal_layouts,keys}`.
All other sections are copied byte for byte. Roll back by using the untouched
baseline. Consumers of custom sections would lose that metadata; these tests
do not establish safety for them.

Both arms matched Node source execution in the generated Node host and
Wasmtime: no output, `hello\n`, `a/b\n`, and `promise\ntimer\n` respectively,
empty stderr and exit 0. A separate Chromium 159.0.8154.6 run intercepted
all requests locally in fresh contexts and observed exactly HTML, host and
WASM for all eight loads, with matching DOM output and exit. Those responses
were uncompressed. Compressed sizes are measured encodings, not observed
network traffic, headers, cache hits or latency.

## Isolating retention

A zero-byte source is **not** the smallest baseline. An `app.ts` containing
only `// Empty` plus LF produced 6,725,006 bytes (2,279,277 gzip) and exported
only memory and startup. The zero-byte build also exported three loop hooks.
To isolate their cost, compile the **same comment-only source** twice with
the flags above, adding this to the second link's `PERRY_EXTRA_LINK_ARGS`:

```text
--export=js_set_event_loop_host_driven --export=js_event_loop_host_driven --export=perry_web_loop_turn
```

Forcing those roots added 1,357 raw bytes (1,102 code, including a 508-byte
`perry_web_loop_turn` in the link map) and 844 gzip bytes. Brotli instead
**fell** by 1,061 bytes. Both variants remained silent and exited 0 under
Node and Wasmtime. The exports alone do not explain the 147,928-byte raw
gap. Do not remove hooks from programs that need them.

The baseline counter failed to link (`perry_ui_state_get` and other UI
symbols missing). No UI size, wasm-opt result (not installed), or projected
production savings are claimed.

### Why the empty entry is larger

The compiler treats a blank entry as **CommonJS** before stripping comments.
In `crates/perry/src/commands/compile/cjs_wrap/detect.rs:47–63`, the early
return preserves an empty exports object for marker packages. A comment
passes that check, then disappears before the token checks. In the same
compile directory, `collect_modules/source_prep.rs:290–324` selects the
wrapper, including unconditionally for an explicit `.cjs` entry.

Recompile in one directory, overwriting only the source and using distinct
output and map names. With `PERRY_DEBUG_CJS_WRAP=1`, both zero bytes and one
space in `app.ts` logged imports of `perry:cjs` and `node:module` and produced
identical 6,872,934-byte modules. The comment logged no wrapper and produced
6,725,006 bytes. As a control, changing the filename to `app.cjs` forced
wrapping for **both** inputs: empty and comment were byte-identical at
6,872,936 bytes. All five runs were silent with exit 0 in the Node host
and Wasmtime.

In this same-path run, the gap was 94,425 bytes of code, 52,394 of data
and 1,109 elsewhere. Sum the hexadecimal sizes of input rows in the link
map's CODE section, excluding symbol aliases: 7,623 extra bytes in
`app_ts.o`, 11,727 in the synthetic CJS object and 75,075 more from the
**same** 122 runtime archive members contributing code (132 across all
sections in both maps). The stripped-module reachability probe decoded all
bodies: 10,490 → 10,705 defined functions, 1,986 → 2,046 distinct table
targets, 3,885,914 → 4,025,427 bytes reachable directly from exports and
2,253,539 → 2,208,451 table-only bytes. These categories can shift when
roots change. Absolute paths affect output bytes; moving the empty fixture
up two directories reduced it by 131 bytes.

**Proposed regression test:** in the size harness, compile blank and
comment-only `app.ts` at the same path and assert the CJS support object
appears only in the blank link map. Keep both fixtures labeled separately,
not a hard byte threshold. Do not remove the marker-package behavior.
