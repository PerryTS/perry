- **Workspace builds clean under `-D warnings` again.** Unused items in
  `perry-wpfacts` and `perry-codegen` are removed or gated with their only
  caller, a `perry-runtime` string test compiles on the pinned toolchain, the
  wasm zlib shims build under edition 2024, and the workspace is formatted
  with the pinned rustfmt.
- **`Reflect.defineProperty` links in every build.** Its runtime declaration
  was gated on `native-frontend-host`, so programs calling it failed to
  compile without that feature.
- **`structuredClone` of an Error keeps a short message.** A message or stack
  of five bytes or fewer is stored inline and was dropped by the host codec.
- **A specialized clone that can throw keeps its stack frame.** Size-admitted
  spec clones are inlined only when their body is frame-silent, so
  `error.stack` lists the caller again.
- **A class declared in a `for (let i …)` body keeps its self-binding.** The
  per-iteration clear of its evaluation owner no longer makes the owner a
  shared-mutable cell, so the class name inside and after the loop is the
  class instead of `undefined`.
