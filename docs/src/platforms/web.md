# Web

`--target web` writes a page directory: `index.html`, `perry-host.js` and the program's WebAssembly module, which runs on Perry's Rust runtime.

```bash
perry app.ts -o dist --target web
perry run web app.ts      # compile, serve on 127.0.0.1 and open the browser
```

See **[WebAssembly / Web](wasm.md)** for the full documentation: how it works, supported features, UI mapping, FFI, threading, limitations, and examples.

## Names

| Name | Meaning |
|------|---------|
| `web` | The page described above. |
| `web-runtime`, `wasm` | Older names of `web`. They still work and print a warning on stderr. |
| `web-legacy` | The previous backend: one HTML file with the module and a JavaScript bridge embedded. It prints a deprecation warning and goes away in the next release. |

## The page directory

```bash
perry compile app.ts --target web -o dist/
python3 -m http.server 8000 --directory dist --bind 127.0.0.1
```

`-o` names a directory (default: `dist`), not a file. Open the page over HTTP, not as a
file. Use one directory for each program. A new build replaces its own files, but not
HTML or JavaScript that you have changed: choose another directory then.

`node dist/perry-host.js` runs the page in a terminal, with Node 26. A program that uses
`perry/ui` needs a browser; see [which parts of the UI work](../internals/web-ui.md).
`--output-type` for libraries and `--no-link` do not work with pages.

## perry run web

```bash
perry run web app.ts
perry run web app.ts --no-open
```

This compiles the page to a temporary directory, serves it on `127.0.0.1` at a free port
and opens the browser, until you press Ctrl-C. It serves only the page's own files. To
ship other files with the page, build it with `perry compile` and host the directory
yourself.

The browser stays closed with `--no-open`, with `--format json`, when `CI` is set, and on
Linux without a display. With `--format json` the command prints one line with the
address, `{"target":"web","url":"http://127.0.0.1:PORT/","directory":"..."}`, and goes on
serving. `--remote` and arguments after `--` are errors.

## Compressed copies

`--brotli` also writes a compressed copy of each file, such as `app.wasm.br`, for a host
that serves such copies. A 4.0 MB module becomes 1.1 MB, and the build takes 5 to 20
seconds longer, so leave it off while you develop. Each build deletes the old copies.

The host may send the `.br` file only if the request's `Accept-Encoding` allows `br`. It
then sends `Content-Encoding: br` and `Vary: Accept-Encoding`, with the type of the plain
file:

| File | `Content-Type` |
|---|---|
| `app.wasm` | `application/wasm` |
| `perry-host.js` | `text/javascript` |
| `index.html` | `text/html; charset=utf-8` |

## Browsers

A page needs WebAssembly JavaScript Promise Integration (JSPI): Chrome or Edge 137, Firefox 153, Safari 27 or later. An older browser, Safari 26 and iOS 26 included, shows a message that names these versions and runs nothing.

## Next Steps

- [WebAssembly / Web](wasm.md) — full target documentation
- [Platform Overview](overview.md) — all platforms
