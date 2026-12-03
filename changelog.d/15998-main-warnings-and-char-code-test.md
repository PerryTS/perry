- **Workspace builds clean under `-D warnings` again.** Unused items in
  `perry-wpfacts` and `perry-codegen` are removed or gated with their only
  caller, a `perry-runtime` string test compiles on the pinned toolchain, the
  wasm zlib shims build under edition 2024, and the workspace is formatted
  with the pinned rustfmt.
