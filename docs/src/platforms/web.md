# Web

`--target web` and `--target wasm` are aliases for the same backend. Both produce a self-contained HTML file with embedded WebAssembly and a JavaScript bridge for DOM widgets.

```bash
perry app.ts -o app --target web    # same output as --target wasm
open app.html
```

See **[WebAssembly / Web](wasm.md)** for the full documentation: how it works, supported features, UI mapping, FFI, threading, limitations, and examples.

## One target, two names

`--target web` is parsed as `--target wasm`: both are routed to `compile_for_wasm`, which runs the `perry-codegen-wasm` backend. The CLI has no JavaScript-emitting browser backend, so `--target web` never produces a transpiled `.js` application; the output is the same HTML + WASM bundle as `--target wasm`.

Browser apps therefore get near-native performance, FFI imports, and Web Worker threading. The DOM widget runtime is embedded in `wasm_runtime.js`.

## Next Steps

- [WebAssembly / Web](wasm.md) — full target documentation
- [Platform Overview](overview.md) — all platforms
