- **Shadow stack reaches its state through the hot-TLS cache on every
  target.** `SHADOW` (`perry-runtime` `gc/roots/shadow_stack.rs`) is a
  `perry_thread_local!` everywhere except single-threaded wasm, instead of only
  on Apple aarch64. The Linux debug `cargo-test` SIGSEGV that kept it
  Darwin-only (#10709) needed `tls_hot::fill` to reach a `HotKey` and re-enter
  itself; every thread-local `fill` resolves is now const-initialized, so no
  initializer runs inside it, and the stack-limit query it starts with touches
  raw thread-locals only. With `SHADOW` forced onto the cache, the
  `perry-runtime` debug unit tests pass on Linux x86_64 (7497 tests, 0
  failures).
