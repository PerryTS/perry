- **Workspace builds clean under `-D warnings` again.** Unused items in
  `perry-wpfacts` and `perry-codegen` are removed or gated with their only
  caller, and a `perry-runtime` string test compiles on the pinned toolchain.
