- **Proper tail calls under `--platform bun` on WebAssembly.** `--target
  wasip1`, `wasip2` and `web` builds now make a JS call in tail position reuse
  its caller's frame through the wasm `return_call` instruction, as native
  targets already did: a function releases its GC shadow frame before the
  jump. The default (Node) build is unchanged.
