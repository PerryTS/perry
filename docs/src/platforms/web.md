# Web

`--target web` compiles a program to a page for the browser. The program runs as WebAssembly, and
[`perry/ui`](../ui/overview.md) uses HTML elements.

```typescript
{{#include ../../examples/platforms/ui/counter_app.ts:counter}}
```

```bash
perry run web app.ts                          # build, serve and open the browser
perry compile app.ts --target web -o dist     # only build
```

The page needs **Chrome or Edge 137, Firefox 153 or Safari 27**, or later. An older browser shows a message with these
versions and runs nothing.

To run WebAssembly outside the browser, see [WASI](wasi.md).

## The page directory

`-o` names a directory (default: `dist`). It gets `index.html`, `perry-host.js` and the module `app.wasm`. Use one
directory for each program. A new build replaces its own files; if you have changed one of them, it stops.

Serve the directory over HTTP; opening `index.html` as a file does not work:

```bash
python3 -m http.server 8000 --directory dist --bind 127.0.0.1
```

Send `app.wasm` as exactly `Content-Type: application/wasm`: the browser then compiles it while it downloads. If the page
has a content security policy, it needs `script-src 'self' 'wasm-unsafe-eval'` and `style-src 'self'`.

A `perry/ui` program fills the window. For an app inside a longer page, change that with CSS:

```css
html, body { height: auto; overflow: visible; }
#perry-root { overflow: visible; }
```

`node dist/perry-host.js` runs a program without windows in a terminal.

## perry run web

This serves the page on `127.0.0.1`, at a free port, until you press Ctrl-C. It serves only the files of the page. The
browser stays closed with `--no-open`, with `--format json`, in CI and on Linux without a display. With `--format json` it
prints one line with the address:

```json
{"target":"web","url":"http://127.0.0.1:PORT/","directory":"..."}
```

## Compressed copies

`--brotli` also writes a compressed copy of each file, such as `app.wasm.br`. It is about a quarter of the size, and the
build takes some seconds longer. Your host must send it only when the request's `Accept-Encoding` allows `br`, with
`Content-Encoding: br`, `Vary: Accept-Encoding` and the type of the plain file:

| File | `Content-Type` |
|---|---|
| `app.wasm` | `application/wasm` |
| `perry-host.js` | `text/javascript` |
| `index.html` | `text/html; charset=utf-8` |

## What works differently in a browser

- **Output** of `console.log` goes to the developer tools.
- **`fetch`** is the browser's, so its rules for other sites (CORS) and cookies apply. A failed one says only
  `TypeError: fetch failed`, with the code `ERR_WEB_FETCH`.
- **Files** live in memory: there is an empty `/tmp`, and everything is gone when the page closes.
- **Settings and keychain** use `localStorage`. **The keychain is not encrypted there.**
- **Threads:** `perry/thread` works, but one task after the other.
- **Servers, UDP, raw sockets and child processes** do not work.
- **Deep recursion** ends the program at about 1000 to 8000 calls, and `try` cannot catch it.
- **Time and language** are those of the browser.
- **Some widgets are missing.** A program that uses one [does not build](../ui/more-widgets.md).

A page can call JavaScript: see [Call JavaScript of the page](web-javascript.md).

### Symbols

A browser has no system symbols. `ImageSymbol("star.fill")` shows the file `symbols/star.fill.svg` that you put beside the
page, in the colour of `imageSetTint`. Apple does not let you give out its own symbols; take an open icon set.

## Files under Node {#files}

With `node dist/perry-host.js` a program can use real directories. List them in `PERRY_WEB_PREOPEN`, separated by `:`:

```sh
PERRY_WEB_PREOPEN="$PWD:/tmp" node dist/perry-host.js
```

- Each directory must exist and has the same path in the program. Other files cannot be reached.
- A path that leaves these directories through `..` or a symlink is refused.
- Another process that changes a listed directory at the same time is not guarded against.
- File modes and owners do not exist. `fs.watch` looks for changes with a timer.
- It does not work on Windows.
