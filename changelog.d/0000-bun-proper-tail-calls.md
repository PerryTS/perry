- **Proper tail calls under `--platform bun`.** A JS call in tail position
  (`return f(x)`, including through a ternary) now reuses its caller's frame in
  a `--platform bun` build, as JavaScriptCore does, so mutual recursion such as
  `isOdd(10_000_001)` no longer throws `RangeError: Maximum call stack size
  exceeded`. The default (Node) build keeps every frame. A caller that passes
  the address of its own stack slots to a runtime helper still keeps its frame.
