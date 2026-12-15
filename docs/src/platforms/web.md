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

## Browsers

A page needs WebAssembly JavaScript Promise Integration (JSPI): Chrome or Edge 137, Firefox 153, Safari 27 or later. An older browser, Safari 26 and iOS 26 included, shows a message that names these versions and runs nothing.

## Next Steps

- [WebAssembly / Web](wasm.md) — full target documentation
- [Platform Overview](overview.md) — all platforms
