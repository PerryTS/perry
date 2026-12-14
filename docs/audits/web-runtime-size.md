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

## Integrated counter — b8353ae6ee checkout

The CLI now builds `// Empty` plus LF at `empty/app.ts`, archives that
directory as `comment/`, then builds the zero-byte marker at the same path.
The test checks both link maps for the application object under the same
build directory and the synthetic CJS object only in the marker build.
Both ran silently in both engines before and after metadata trimming.
The marker added 147,928 raw and 48,567 gzip bytes in this run. The test
guards reachability, not byte counts or a change to marker semantics.

These are frozen **ff6d477eb6** binaries, not a rebuild of the checkout.
The CLI and runtime sources match; the revisions differ in codegen.

- Compiler SHA-256: `0d87245182cd4646143bafe615d621e5b83c3564e46661a0c6b9772234cb4db7`
- Archive SHA-256: `7861bf9678adada3f9b727bc7e4b9ccafdbe236972e580b1277cd3ba461f53f4`

### What the counter adds

Each cell is raw / gzip-9 bytes. These builds used one directory and one
`counter.ts` path, not the CLI's separate `console/app.ts` fixture.

| Asset | Console | Counter | Increase |
| --- | ---: | ---: | ---: |
| WASM | 6,733,466 / 2,282,893 | 7,278,164 / 2,461,207 | 544,698 / 178,314 |
| Host JS | 7,405 / 2,533 | 18,934 / 6,473 | 11,529 / 3,940 |
| HTML | 251 / 194 | 251 / 194 | 0 / 0 |
| Whole page | 6,741,122 / 2,285,620 | 7,297,349 / 2,467,874 | 556,227 / 182,254 |

Guest code grew from 6,146,039 to 6,511,331 bytes (+365,292), data from
563,900 to 742,098 (+178,198), and other sections by 1,208. Using the
CODE input-row method above, the runtime archive accounts for 363,442
of the extra code bytes, the application object for 1,841 and feature
installs for 9. This measures linked inputs, not bytes executed on click.
Guest growth accounts for 97.8% of the gzip page increase.

### Reversible link probe

With the same environment and versions as above, run from the repository:

```sh
probe=$(mktemp -d) && (
set -eu
example="$PWD/docs/examples/ui/counter.ts"
cd "$probe" || exit 1
printf 'Probe directory: %s\n' "$PWD"
export TMPDIR="$PWD" PERRY_NO_AUTO_OPTIMIZE=1
for source in console counter; do
    if [ "$source" = console ]; then
        printf 'console.log("hello");\n' > counter.ts
    else
        cp "$example" counter.ts
    fi
    for arm in normal o3; do
        out="$source-$arm"
        export PERRY_EXTRA_LINK_ARGS="-Map=$out.map"
        if [ "$arm" = o3 ]; then export PERRY_EXTRA_LINK_ARGS="$PERRY_EXTRA_LINK_ARGS -O3"; fi
        "$PERRY_BIN" compile counter.ts --target web-runtime --no-cache -o "$out"
    done
    diff -rq "$source-normal" "$source-o3"
done
)
```

Profile the three files per directory with `web_runtime_size.profile`
and sum each metric independently. Increasing wasm-ld's optimization
level with `-O3` saved **0 raw and 0 gzip bytes**: all three assets were
byte-identical for each pair. Explicit `--compress-relocations` also
produced identical files; the stripped link already requests it
(`link/wasi.rs`, `link_args`). Neither flag justifies a new default.
This tests linker options, not rebuilding the archive for size.

For each arm, `node perry-host.js` and Wasmtime on `counter.wasm` in the
**console** directory printed `hello` plus LF, empty stderr, exit 0.
For UI, run the following from the repository root in the same shell
after a successful probe. With `playwright-core` and Chromium installed,
this checks both existing outputs without recompiling. For a new shell,
set `probe` to the absolute directory printed above.

```sh
node -e '
const { chromium } = require("playwright-core");
const { check } = require("./scripts/web_runtime_counter.cjs");
(async () => {
    for (const dir of process.argv.slice(1)) await check(chromium, dir);
})().catch(error => { console.error(error); process.exitCode = 1; });
' "${probe:?run the probe first}/counter-normal" "$probe/counter-o3"
```

The check served the three local assets by interception,
aborted other requests, and observed 0 → 3 via real button clicks, then
30 after 27 DOM clicks, exit 0 on disposal and no update on another
click. No page errors occurred. The UI was not run as a console program.

### Isolating two installer calls

The counter's feature installer calls the JSON engine and Unicode property
installers even though this particular counter does not need them. To measure
their marginal cost, capture the same counter link with wasm-ld's
`--reproduce`, resolve the captured import allowlist inside the replay
directory, and require a byte-identical replay before changing anything.
In disposable links only, use `--wrap` with a three-byte no-op function body
for `js_runtime_install_regex_unicode`, `js_runtime_install_json_engine`,
or both. Leave the global text installer intact. These are not shipping flags.

| Calls suppressed | Page raw | Page gzip-9 | Page Brotli-6 | Gzip saved |
| --- | ---: | ---: | ---: | ---: |
| Neither | 7,297,349 | 2,467,873 | 1,960,460 | 0 |
| Unicode | 7,074,426 | 2,402,721 | 1,901,498 | 65,152 |
| JSON | 7,051,881 | 2,381,831 | 1,889,239 | 86,042 |
| Both | 6,828,895 | 2,317,582 | 1,831,593 | 150,291 |

Compare within this replay, not across scratch paths. JS and HTML were
identical across all four arms. The combined gzip saving was 903 bytes less
than the sum of the two isolated savings. Every arm reached 30 and disposed
in offline Chromium and WebKit.

The counter is not a safety test for dropping either installer. Literal
and dynamically constructed Unicode property regexes matched Node normally
but failed without Unicode installation. A dynamic input to `JSON.parse`
still produced 42 in the generated Node host and Wasmtime without the JSON
installer because the application referenced the parser directly. That test
does not exercise indirect consumers. Any narrower selection must account
for other producers, not just syntax in the entry point.
