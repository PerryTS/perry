### Changed

- **Breaking:** `--target web` now means the page `web-runtime` produced: a directory holding `index.html`, `perry-host.js` and the module, which runs on Perry's Rust runtime. `-o` names that directory, so `-o app` gives `app/` instead of `app.html`, an existing file at that path stops the compile, and `-o x.html` and `-o x.wasm` are refused with a message that names the directory form (for a standalone module, `--target wasip1`). `--minify` has no effect for `web` and says so. The page needs WebAssembly JavaScript Promise Integration: Chrome and Edge 137, Firefox 153, Safari 27 or later. An older browser, Safari 26 and iOS 26 included, shows a message that names these versions and runs nothing. A perry built without `target-wasi` fails `--target web` and says how to get one; it never falls back to the previous backend.
- `--target web-runtime` and `--target wasm` still work and mean `web`, with a warning on stderr. `perry run web-runtime`, `perry run wasm`, `perry publish web-runtime` and `perry publish wasm` do the same; `perry publish web` sends the same `web` to the build hub as before.
- The previous browser backend is `--target web-legacy` (also `perry run web-legacy`): one HTML file, `-o x.wasm` for the raw module, `--minify`. It prints a deprecation warning and goes away in the next release; `perry publish web-legacy` is refused before consent or upload.
- **Breaking:** `perry run web --remote` is refused ("a web page builds locally only; drop --remote"), and the message names `perry publish web` as the remote route. `perry run web-legacy --remote` is refused the same way before anything is uploaded, because the hub has no target by that name.
- `scripts/parity.py` has `--mode web` for the page and `--mode web-legacy` for the previous backend (`--mode web-runtime` still selects the page).

### Fixed

- `perry run web-runtime` has tests for the browser opener that must not delay Ctrl-C and must print the URL when it exits non-zero, and its test teardown stops the server with SIGINT so its directory is removed.
