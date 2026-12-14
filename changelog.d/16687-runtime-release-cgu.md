- **Faster release builds of the runtime.** `cargo build --release` now
  compiles `perry-runtime` with the 16 codegen units the shipped `prod` build
  already uses, instead of one. A clean release build drops from about 230 s
  to 194 s on Apple silicon, and the local runtime matches the released one.
