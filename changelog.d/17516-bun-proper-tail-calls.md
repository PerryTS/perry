- **Proper tail calls under `--platform bun`.** A JS call in tail position
  (`return f(x)`, including through a ternary) to a function with the same
  calling convention now reuses its caller's frame in a `--platform bun` build
  on targets with native stack roots (not ARM64 Windows or WebAssembly), as
  JavaScriptCore does, so mutual recursion such as `isOdd(10_000_001)` no
  longer throws `RangeError: Maximum call stack size exceeded`. Each such call
  polls the interrupt word, so `worker.terminate()` still stops an endless
  tail recursion. The default (Node) build keeps every frame, as do
  `--debug-symbols` builds and callers that pass the address of their own
  stack slots to a runtime helper.
