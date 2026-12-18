- **Shadow stack reaches its state through the hot-TLS cache on every
  target.** `SHADOW` (`perry-runtime` `gc/roots/shadow_stack.rs`) is a
  `perry_thread_local!` everywhere except single-threaded wasm, instead of only
  on Apple aarch64. It was kept Darwin-only after a Linux debug `cargo-test`
  SIGSEGV (#10709) whose suspected path, `tls_hot::fill` reaching a `HotKey`
  and re-entering itself, is closed: every thread-local `fill` resolves is
  const-initialized, and the stack-limit query it starts with touches raw
  thread-locals only. Separately, with `SHADOW` forced onto the cache the
  `perry-runtime` debug unit tests pass on Linux x86_64 (7497 tests, 0
  failures). The guard that frees the shadow buffer at thread exit is a
  `perry_thread_local!` too, so on Android it runs before the pool releases
  `SHADOW` instead of finding it gone and leaking the buffer.
